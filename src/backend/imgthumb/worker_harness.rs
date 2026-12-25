// Isolated re-exec test worker harness for forkjail image thumbnail tests.
use super::*;
use crate::backend::workerlink::{read_byte, Heard};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

unsafe extern "C" {
    fn _exit(code: c_int) -> !;
    fn close_range(first: u32, last: u32, flags: c_int) -> c_int;
}

const CLOSE_RANGE_CLOEXEC: c_int = 4;
const WORKER_HELPER_TEST: &str =
    "backend::imgthumb::worker_tests::harness::isolated_test_worker_helper";
const WORKER_IDLE_MS_ENV: &str = "FLEA_IMGTHUMB_TEST_WORKER_IDLE_MS";
const WORKER_NO_JPEG_ENV: &str = "FLEA_IMGTHUMB_TEST_WORKER_NO_JPEG";
const WORKER_NO_WEBP_ENV: &str = "FLEA_IMGTHUMB_TEST_WORKER_NO_WEBP";
const WORKER_NO_FREETYPE_ENV: &str = "FLEA_IMGTHUMB_TEST_WORKER_NO_FREETYPE";

// Re-executes this test binary as a clean single-threaded worker so parallel tests never inherit
// sibling FDs, allocator locks, or a >2 GiB multithreaded VmSize under RLIMIT_AS.
pub(super) fn spawn_test_worker_on(theirs: OwnedFd, codecs: Codecs, idle: Duration) -> Child {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        WORKER_HELPER_TEST,
        "--test-threads=1",
        "--nocapture",
    ])
    .env(WORKER_IDLE_MS_ENV, idle.as_millis().to_string())
    .env("MALLOC_ARENA_MAX", "2")
    .stdin(Stdio::from(theirs))
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    for (env, absent) in [
        (WORKER_NO_JPEG_ENV, codecs.jpeg.is_none()),
        (WORKER_NO_WEBP_ENV, codecs.webp.is_none()),
        (WORKER_NO_FREETYPE_ENV, codecs.freetype.is_none()),
    ] {
        if absent {
            cmd.env(env, "1");
        } else {
            cmd.env_remove(env);
        }
    }
    // SAFETY: pre_exec only marks inherited descriptors >= 3 close-on-exec before execve().
    unsafe {
        cmd.pre_exec(|| {
            if close_range(3, u32::MAX, CLOSE_RANGE_CLOEXEC) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    cmd.spawn().expect("spawn isolated test worker")
}

#[test]
fn isolated_test_worker_helper() {
    let Some(idle_ms) = std::env::var(WORKER_IDLE_MS_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return;
    };
    let Some(abi) = landlock_abi() else {
        // SAFETY: isolated helper exits directly when Landlock is unavailable.
        unsafe { _exit(1) };
    };
    let mut codecs = Codecs::load().expect("codecs");
    if std::env::var_os(WORKER_NO_JPEG_ENV).is_some() {
        codecs.jpeg = None;
    }
    if std::env::var_os(WORKER_NO_WEBP_ENV).is_some() {
        codecs.webp = None;
    }
    if std::env::var_os(WORKER_NO_FREETYPE_ENV).is_some() {
        codecs.freetype = None;
    }
    wait_for_main_thread_parked();
    // SAFETY: spawn_test_worker_on placed the request socketpair end on stdin (fd 0) before exec.
    let requests = unsafe { OwnedFd::from_raw_fd(0) };
    let code = serve_until_idle(&requests, abi, Duration::from_millis(idle_ms), &|payload| {
        plan(payload, codecs)
    });
    // SAFETY: isolated helper exits directly with serve_until_idle's exit code.
    unsafe { _exit(code) };
}

pub(crate) fn spawn_test_worker(codecs: Codecs, _abi: i64, idle: Duration) -> (Child, OwnedFd) {
    let (mine, theirs) = fdpass::pair().unwrap();
    (spawn_test_worker_on(theirs, codecs, idle), mine)
}

pub(crate) fn finish_test_worker(sock: OwnedFd, mut child: Child) {
    drop(sock);
    let status = child.wait().expect("wait isolated test worker");
    assert!(status.success(), "isolated test worker exited {status:?}");
}

pub(crate) fn send_job(
    sock: &OwnedFd,
    input: &std::path::Path,
    output: &std::path::Path,
    size: u32,
    flags: u8,
) -> Heard {
    let in_f = std::fs::File::open(input).unwrap();
    let out_f = std::fs::OpenOptions::new()
        .write(true)
        .open(output)
        .unwrap();
    let (reply, theirs) = fdpass::pair().unwrap();
    let mut payload = [0u8; REQUEST_BYTES];
    payload[..4].copy_from_slice(&size.to_le_bytes());
    payload[4] = flags;
    fdpass::send(
        sock.as_raw_fd(),
        &payload,
        &[in_f.as_raw_fd(), out_f.as_raw_fd(), theirs.as_raw_fd()],
    )
    .unwrap();
    drop(theirs);
    read_byte(&reply, JOB_TIMEOUT + Duration::from_secs(10))
}

// libtest runs each test on a spawned thread even with --test-threads=1; wait for the main
// thread to park in rx.recv() so fork() inside serve_until_idle never inherits a live allocator lock.
fn wait_for_main_thread_parked() {
    let stat_path = format!("/proc/self/task/{}/stat", std::process::id());
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let mut buf = [0u8; 512];
    while std::time::Instant::now() < deadline {
        let parked = std::fs::File::open(&stat_path)
            .and_then(|mut f| std::io::Read::read(&mut f, &mut buf))
            .ok()
            .and_then(|n| {
                let line = &buf[..n];
                let rparen = line.iter().rposition(|&b| b == b')')?;
                line.get(rparen + 2).copied()
            })
            == Some(b'S');
        if parked {
            return;
        }
        std::thread::yield_now();
    }
}
