// Forkjail worker resilience, adversarial fallback, confinement, lazy-start, and idle-exit tests.
use super::*;
use crate::backend::child::Ran;
use crate::backend::testdir::TestDir;
use crate::backend::workerlink::{read_byte, Heard};
use flea::forkjail::{confine, BAD_IMAGE, FAILED, JOB_MACHINE, NO_CODEC, NO_SPACE, SUCCEEDED};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};

#[path = "worker_harness.rs"]
mod harness;
use harness::spawn_test_worker_on;
pub(super) use harness::{finish_test_worker, send_job, spawn_test_worker};

unsafe extern "C" {
    fn fork() -> c_int;
    fn _exit(code: c_int) -> !;
    fn getrlimit(resource: c_int, limit: *mut RLimit) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

const F_GETFD: c_int = 1;
const CONFINE_HELPER_TEST: &str =
    "backend::imgthumb::worker_tests::confined_image_child_enforces_landlock_seccomp_nofile_and_no_new_privs";
const CONFINE_DIR_ENV: &str = "FLEA_IMGTHUMB_TEST_CONFINE_DIR";

fn build_header_bomb_png(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut typed = b"IHDR".to_vec();
    typed.extend_from_slice(&ihdr);
    let mut crc = 0xFFFF_FFFFu32;
    for &b in &typed {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    crc ^= 0xFFFF_FFFF;
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(&typed);
    out.extend_from_slice(&crc.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(b"IEND\xAE\x42\x60\x82");
    out
}

#[test]
fn adversarial_inputs_return_fallback_and_parent_worker_keeps_serving() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP adversarial worker test: kernel lacks Landlock ABI >= 3");
        return;
    };
    let codecs = Codecs::load().expect("codecs");
    let dir = TestDir::new("imgthumb-adversarial");
    let (pid, sock) = spawn_test_worker(codecs, abi, Duration::from_secs(30));

    let corrupt_jpg = dir.join("corrupt.jpg");
    std::fs::write(&corrupt_jpg, b"\xFF\xD8\xFF\xE0broken-jpeg-bytes").unwrap();
    let corrupt_png = dir.join("corrupt.png");
    std::fs::write(&corrupt_png, b"\x89PNG\r\n\x1a\ntruncated").unwrap();
    let corrupt_webp = dir.join("corrupt.webp");
    std::fs::write(&corrupt_webp, b"RIFF\x20\x00\x00\x00WEBPbad").unwrap();
    let garbage = dir.file("notes.txt", "definitely not an image");
    let empty = dir.file("empty.jpg", "");
    let bomb = dir.join("bomb.png");
    std::fs::write(&bomb, build_header_bomb_png(20_000, 20_000)).unwrap();

    let mut bad_cases: Vec<(std::path::PathBuf, ImageFormat)> = vec![
        (corrupt_jpg, ImageFormat::Jpeg),
        (corrupt_png, ImageFormat::Png),
        (corrupt_webp, ImageFormat::Webp),
        (garbage, ImageFormat::Jpeg),
        (empty, ImageFormat::Png),
        (bomb, ImageFormat::Png),
    ];
    if Command::new("magick").arg("--version").output().is_ok() {
        let cmyk = dir.join("cmyk.jpg");
        assert!(Command::new("magick")
            .args(["-size", "64x64", "xc:cyan", "-colorspace", "CMYK"])
            .arg(&cmyk)
            .status()
            .unwrap()
            .success());
        bad_cases.push((cmyk, ImageFormat::Jpeg));
    }

    for (i, (path, fmt)) in bad_cases.iter().enumerate() {
        let out = dir.file(&format!("bad_{i}.png"), "");
        let heard = send_job(&sock, path, &out, 256, fmt.as_byte());
        let expected = match fmt {
            ImageFormat::Webp if codecs.webp.is_some() => BAD_IMAGE,
            ImageFormat::Webp => NO_CODEC,
            ImageFormat::Jpeg if codecs.jpeg.is_none() => NO_CODEC,
            _ => FAILED,
        };
        assert!(
            matches!(heard, Heard::Byte(byte) if byte == expected),
            "{path:?}: heard={heard:?}"
        );
        assert_eq!(std::fs::metadata(&out).unwrap().len(), 0);
    }

    // Parent worker must still be alive and immediately serve a valid PNG after all bad inputs.
    let valid_pixels = vec![42u8; 320 * 160 * 3];
    let valid_png = dir.join("valid.png");
    std::fs::write(
        &valid_png,
        codecs.png.encode(&valid_pixels, 320, 160, 3).unwrap(),
    )
    .unwrap();
    let good_out = dir.file("good.png", "");
    let heard = send_job(
        &sock,
        &valid_png,
        &good_out,
        256,
        ImageFormat::Png.as_byte(),
    );
    assert!(matches!(heard, Heard::Byte(SUCCEEDED)), "heard={heard:?}");
    let written = std::fs::read(&good_out).unwrap();
    let dec = codecs.png.decode(&written).unwrap();
    assert_eq!((dec.width, dec.height), (256, 128));

    finish_test_worker(sock, pid);
}

#[test]
fn idle_worker_exits_cleanly_after_timeout() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP idle_worker_exits_cleanly_after_timeout: no Landlock");
        return;
    };
    let codecs = Codecs::load().expect("codecs");
    let started = std::time::Instant::now();
    let (mut child, _sock) = spawn_test_worker(codecs, abi, Duration::from_millis(120));
    let status = child.wait().expect("wait idle worker");
    assert_eq!(status.code(), Some(0));
    assert!(
        started.elapsed() >= Duration::from_millis(100),
        "idle worker exited too early: {:?}",
        started.elapsed()
    );
}

fn run_confined_probe(dir: &std::path::Path, abi: i64) -> ! {
    let in_f = std::fs::File::open(dir.join("in.bin")).unwrap();
    let out_f = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("report.txt"))
        .unwrap();
    let probe_path = dir.join("forbidden.txt");
    let code = if confine(in_f.as_raw_fd(), out_f.as_raw_fd(), abi, LIMITS).is_some()
        && tighten_nofile()
    {
        let status = std::fs::read_to_string("/proc/thread-self/status").unwrap_or_default();
        let nnp = status.lines().any(|l| l.starts_with("NoNewPrivs:\t1"));
        let seccomp = status.lines().any(|l| l.starts_with("Seccomp:\t2"));
        let mut nofile = RLimit {
            current: 0,
            maximum: 0,
        };
        // SAFETY: nofile is a valid writable RLimit struct.
        unsafe { getrlimit(RLIMIT_NOFILE, &mut nofile) };
        let write_blocked = std::fs::OpenOptions::new()
            .write(true)
            .open("/proc/self/fd/3")
            .is_err();
        let create_blocked = std::fs::write(&probe_path, b"x").is_err();
        // SAFETY: fork inside seccomp filter must fail with EPERM.
        let fork_blocked = unsafe { fork() } < 0;
        let open_fds: Vec<c_int> = (0..64)
            // SAFETY: fcntl(F_GETFD) queries fd existence without side effects.
            .filter(|&fd| unsafe { fcntl(fd, F_GETFD, 0 as c_int) } >= 0)
            .collect();
        let line = format!(
            "nnp={nnp} seccomp={seccomp} nofile={} write_blocked={write_blocked} create_blocked={create_blocked} fork_blocked={fork_blocked} fds={open_fds:?}",
            nofile.current
        );
        // SAFETY: OUTPUT_FD holds the report file descriptor installed by confine().
        let out_file = unsafe { std::fs::File::from_raw_fd(OUTPUT_FD) };
        let mut out = std::mem::ManuallyDrop::new(out_file);
        let _ = out.write_all(line.as_bytes());
        CHILD_OK
    } else {
        CHILD_MACHINE
    };
    // SAFETY: confined probe child exits directly via _exit.
    unsafe { _exit(code) };
}

#[test]
fn confined_image_child_enforces_landlock_seccomp_nofile_and_no_new_privs() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP confined_image_child: no Landlock");
        return;
    };
    if let Some(dir) = std::env::var_os(CONFINE_DIR_ENV) {
        run_confined_probe(std::path::Path::new(&dir), abi);
    }
    let dir = TestDir::new("imgthumb-confine");
    let _input = dir.file("in.bin", "payload");
    let report = dir.file("report.txt", "");
    let probe_path = dir.join("forbidden.txt");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            CONFINE_HELPER_TEST,
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CONFINE_DIR_ENV, dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(CHILD_OK));
    let got = std::fs::read_to_string(&report).unwrap();
    assert_eq!(
        got,
        "nnp=true seccomp=true nofile=16 write_blocked=true create_blocked=true fork_blocked=true fds=[0, 1, 2, 3, 4]"
    );
    assert!(!probe_path.exists());
}

#[test]
fn serve_until_idle_drains_request_queued_at_deadline() {
    let Some(_abi) = landlock_abi() else {
        eprintln!("SKIP serve_until_idle_drains_request_queued_at_deadline: no Landlock");
        return;
    };
    let codecs = Codecs::load().expect("codecs");
    let dir = TestDir::new("imgthumb-idle-boundary");
    let pixels = vec![120u8; 64 * 32 * 3];
    let src = dir.join("in.png");
    std::fs::write(&src, codecs.png.encode(&pixels, 64, 32, 3).unwrap()).unwrap();
    let out = dir.file("out.png", "");
    let (mine, theirs) = fdpass::pair().unwrap();
    let in_f = std::fs::File::open(&src).unwrap();
    let out_f = std::fs::OpenOptions::new().write(true).open(&out).unwrap();
    let (reply, reply_worker) = fdpass::pair().unwrap();
    let mut payload = [0u8; REQUEST_BYTES];
    payload[..4].copy_from_slice(&256u32.to_le_bytes());
    payload[4] = ImageFormat::Png.as_byte();
    fdpass::send(
        mine.as_raw_fd(),
        &payload,
        &[
            in_f.as_raw_fd(),
            out_f.as_raw_fd(),
            reply_worker.as_raw_fd(),
        ],
    )
    .unwrap();
    drop(reply_worker);
    let mut child = spawn_test_worker_on(theirs, codecs, Duration::ZERO);
    let heard = read_byte(&reply, Duration::from_secs(10));
    assert!(matches!(heard, Heard::Byte(SUCCEEDED)), "heard={heard:?}");
    assert!(std::fs::metadata(&out).unwrap().len() > 0);
    let status = child.wait().expect("wait idle-boundary worker");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn link_starts_lazily_and_rejects_non_regular_inputs_without_spawning() {
    let dir = TestDir::new("imgthumb-lazy");
    let link = link::ImageWorkerLink::new();
    let off = std::env::var("FLEA_THUMB_WORKER").is_ok_and(|v| v == "off")
        || std::env::var("FLEA_IMAGE_THUMB_WORKER").is_ok_and(|v| v == "off");
    if off {
        assert!(link.is_gone());
        return;
    }
    assert!(
        link.is_unstarted(),
        "worker must not start until first image job"
    );
    assert!(!link.is_running());

    let out = dir.file("out.png", "");
    let missing = dir.join("missing.jpg");
    assert!(matches!(
        link.generate(
            &missing,
            &out,
            256,
            ImageFormat::Jpeg,
            Duration::from_secs(1)
        ),
        Some(Ran::NotStarted)
    ));
    assert!(link.is_unstarted(), "missing input must not spawn worker");

    let fifo = dir.join("pipe.jpg");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    assert!(matches!(
        link.generate(&fifo, &out, 256, ImageFormat::Jpeg, Duration::from_secs(1)),
        Some(Ran::NotStarted)
    ));
    assert!(link.is_unstarted(), "fifo input must not spawn worker");
}

#[test]
fn packed_handoff_worker_preserves_png_and_bgra() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP packed handoff worker test: kernel lacks Landlock ABI >= 3");
        return;
    };
    let codecs = Codecs::load().expect("codecs");
    let dir = TestDir::new("imgthumb-packed");
    let source = dir.join("source.png");
    let input = [12, 34, 56, 78, 15, 25, 35, 255];
    std::fs::write(&source, codecs.png.encode(&input, 2, 1, 4).unwrap()).unwrap();
    let packed = dir.file("packed.tmp", "");
    let png = dir.file("plain.png", "");
    let (pid, sock) = spawn_test_worker(codecs, abi, Duration::from_secs(30));
    let format = ImageFormat::Png.as_byte();
    let full = std::path::Path::new("/dev/full");
    if full.exists() {
        let reply = send_job(&sock, &source, full, 256, format | RAW_PACK_FLAG);
        assert!(matches!(reply, Heard::Byte(NO_SPACE)), "reply={reply:?}");
        eprintln!("/dev/full produced NO_SPACE through the forked worker");
    }
    let unreadable = send_job(&sock, source.parent().unwrap(), &packed, 256, format);
    assert!(
        matches!(unreadable, Heard::Byte(JOB_MACHINE)),
        "unreadable={unreadable:?}"
    );
    let packed_reply = send_job(&sock, &source, &packed, 256, format | RAW_PACK_FLAG);
    let png_reply = send_job(&sock, &source, &png, 256, format);
    finish_test_worker(sock, pid);
    assert!(
        matches!(packed_reply, Heard::Byte(SUCCEEDED)),
        "packed_reply={packed_reply:?}"
    );
    assert!(
        matches!(png_reply, Heard::Byte(SUCCEEDED)),
        "png_reply={png_reply:?}"
    );
    let bytes = std::fs::read(packed).unwrap();
    let (w, h, bgra, png_bytes) = flea::rawthumb::unpack_pak(&bytes).unwrap();
    assert_eq!((w, h), (2, 1));
    assert_eq!(bgra, [56, 34, 12, 78, 35, 25, 15, 255]);
    assert_eq!(png_bytes, std::fs::read(png).unwrap());
}

#[test]
fn write_error_exit_distinguishes_output_exhaustion_from_machine_errors() {
    let exit = |errno| write_error_exit(&std::io::Error::from_raw_os_error(errno));
    assert_eq!(exit(libc::ENOSPC), CHILD_NO_SPACE);
    assert_eq!(exit(libc::EIO), CHILD_JOB_MACHINE);
}
