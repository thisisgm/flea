use super::*;
use crate::backend::fifotest::{mkfifo, within};
use crate::backend::imgthumb::{Codecs, RAW_PACK_FLAG};
use crate::backend::jail::{AtomicSandboxPid, Jailed};
use crate::backend::testdir::TestDir;
use crate::fdpass;
use flea::forkjail::{FAILED, NOT_STARTED, NO_SPACE, SUCCEEDED};
use std::fs::{DirBuilder, File};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const COUNT_LIMIT: usize = 128;
const BYTE_LIMIT: u64 = 32 * 1024 * 1024;

fn runtime_for_test(test: &str) -> Option<PathBuf> {
    runtime_for_test_in(module_path!(), test)
}

pub(super) fn runtime_for_test_in(module: &str, test: &str) -> Option<PathBuf> {
    const CHILD: &str = "FLEA_TEST_IMGTHUMB_HANDOFF_CHILD";
    if std::env::var_os(CHILD).as_deref() != Some(test.as_ref()) {
        let sandbox = TestDir::new("imgthumb-handoff");
        let runtime = sandbox.join("runtime");
        DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let exact = format!("{}::{test}", module.split_once("::").unwrap().1);
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture"])
            .env(CHILD, test)
            .env("XDG_RUNTIME_DIR", runtime)
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.is_absolute());
    assert!(runtime
        .parent()
        .is_some_and(|p| p.join(".flea-test-sandbox").is_file()));
    Some(runtime)
}

fn usage(dir: &Path) -> (usize, u64) {
    fs::read_dir(dir)
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bgra"))
        .fold((0, 0), |(count, bytes), entry| {
            (count + 1, bytes + entry.metadata().unwrap().len())
        })
}

#[test]
fn run_and_publish_trims_before_worker() {
    let Some(runtime) = runtime_for_test("run_and_publish_trims_before_worker") else {
        return;
    };
    let dir = runtime.join("flea-raw");
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let now = SystemTime::now();
    for i in 0..COUNT_LIMIT + 4 {
        let raw = File::create(dir.join(format!("old-{i:03}.bgra"))).unwrap();
        raw.set_len(BYTE_LIMIT / COUNT_LIMIT as u64).unwrap();
        raw.set_modified(now - Duration::from_secs(120)).unwrap();
    }
    let stale = dir.join(".pak-stale.tmp");
    File::create(&stale)
        .unwrap()
        .set_modified(now - Duration::from_secs(120))
        .unwrap();

    let source = runtime.join("source.png");
    let pixels = [12, 34, 56, 78];
    let png = Codecs::load()
        .unwrap()
        .png
        .encode(&pixels, 1, 1, 4)
        .unwrap();
    fs::write(&source, &png).unwrap();
    let pak = rawthumb::pack_bgra_and_png(&pixels, 1, 1, 4, &png).unwrap();

    let (mine, theirs) = fdpass::pair().unwrap();
    let jailed = Jailed {
        child: Command::new("sleep").arg("30").spawn().unwrap(),
        sandbox_pid: Arc::new(AtomicSandboxPid::empty_status()),
    };
    let worker = ImageWorkerLink::with_running_and_spawner(jailed, mine, None);
    let worker_dir = dir.clone();
    let responder = std::thread::spawn(move || {
        let job = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
        assert_eq!(job.payload[4], ImageFormat::Png.as_byte() | RAW_PACK_FLAG);
        let mut fds = job.fds.into_iter().skip(1);
        let mut output = File::from(fds.next().unwrap());
        let reply = fds.next().unwrap();
        assert!(!stale.exists());
        assert_eq!(usage(&worker_dir), (COUNT_LIMIT, BYTE_LIMIT));
        output.write_all(&pak).unwrap();
        fdpass::send_byte(&reply, SUCCEEDED).unwrap();
    });

    let temp = runtime.join("stamped.tmp");
    let final_path = runtime.join("00112233445566778899aabbccddeeff.png");
    let request = Request {
        abs: &source,
        temp: &temp,
        key_uri: "file:///source.png",
        mtime: 42,
        final_path: &final_path,
        source: None,
    };
    assert!(matches!(
        run_and_publish(&worker, &request, ImageFormat::Png),
        Dispatch::Done(Outcome::Ready(path)) if path == final_path
    ));
    let (count, bytes) = usage(&dir);
    assert_eq!(count, COUNT_LIMIT);
    assert!(bytes <= BYTE_LIMIT);
    assert!(fs::read(&final_path)
        .unwrap()
        .starts_with(b"\x89PNG\r\n\x1a\n"));

    responder.join().unwrap();
}

fn check_worker_reply(test: &str, verdict: u8) {
    let Some(runtime) = runtime_for_test(test) else {
        return;
    };
    let dir = runtime.join("flea-raw");
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let source = runtime.join("source.png");
    let pixels = [40, 30, 20, 255];
    let png = Codecs::load()
        .unwrap()
        .png
        .encode(&pixels, 1, 1, 4)
        .unwrap();
    fs::write(&source, &png).unwrap();
    let pending = runtime.join("ffeeddccbbaa99887766554433221100.png");
    fs::write(&pending, &png).unwrap();
    rawthumb::publish_raw(&pending, &fs::metadata(&pending).unwrap(), 1, 1, &pixels);
    let sidecar = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "bgra"))
        .unwrap();
    let seeded = fs::read(&sidecar).unwrap();

    let (mine, theirs) = fdpass::pair().unwrap();
    let jailed = Jailed {
        child: Command::new("sleep").arg("30").spawn().unwrap(),
        sandbox_pid: Arc::new(AtomicSandboxPid::empty_status()),
    };
    let worker = ImageWorkerLink::with_running_and_spawner(jailed, mine, None);
    let responder = std::thread::spawn(move || {
        let job = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
        assert_eq!(job.payload[4], ImageFormat::Png.as_byte() | RAW_PACK_FLAG);
        let mut fds = job.fds.into_iter().skip(1);
        let mut output = File::from(fds.next().unwrap());
        if verdict != FAILED {
            output.write_all(b"incomplete pack").unwrap();
        }
        let reply = fds.next().unwrap();
        fdpass::send_byte(&reply, verdict).unwrap();
        if verdict != NOT_STARTED {
            let job = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
            assert_eq!(job.payload[4], ImageFormat::Png.as_byte());
            let mut fds = job.fds.into_iter().skip(1);
            File::from(fds.next().unwrap()).write_all(&png).unwrap();
            fdpass::send_byte(&fds.next().unwrap(), SUCCEEDED).unwrap();
        }
        png
    });

    let temp = runtime.join("stamped.tmp");
    File::create(&temp).unwrap();
    let final_path = runtime.join("00112233445566778899aabbccddeeff.png");
    let request = Request {
        abs: &source,
        temp: &temp,
        key_uri: "file:///source.png",
        mtime: 42,
        final_path: &final_path,
        source: None,
    };
    let dispatch = run_and_publish(&worker, &request, ImageFormat::Png);
    if verdict == NO_SPACE {
        assert!(matches!(dispatch, Dispatch::Unavailable));
        assert_eq!(
            usage(&dir),
            (0, 0),
            "output exhaustion must reclaim sidecars"
        );
    } else {
        assert!(matches!(dispatch, Dispatch::WorkerReply(None)));
        assert_eq!(
            fs::read(&sidecar).ok(),
            Some(seeded),
            "pending sidecar must survive"
        );
    }
    assert!(fs::read_dir(&dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".pak-")
    }));
    if verdict == NOT_STARTED {
        assert!(worker.is_gone());
        responder.join().unwrap();
    } else {
        assert_eq!(worker.generation(), Some(1));
        assert!(matches!(
            request.generate(&worker, ImageFormat::Png),
            Some(Ran::Succeeded)
        ));
        assert_eq!(worker.generation(), Some(1));
        assert_eq!(fs::read(temp).unwrap(), responder.join().unwrap());
    }
}

#[test]
fn packed_refusal_preserves_sidecar_and_worker() {
    check_worker_reply("packed_refusal_preserves_sidecar_and_worker", FAILED);
}

#[test]
fn packed_no_space_reclaims_sidecars_and_returns_unavailable_for_plain_retry() {
    check_worker_reply(
        "packed_no_space_reclaims_sidecars_and_returns_unavailable_for_plain_retry",
        NO_SPACE,
    );
}

#[test]
fn packed_worker_setup_failure_preserves_sidecar_and_retires_worker() {
    check_worker_reply(
        "packed_worker_setup_failure_preserves_sidecar_and_retires_worker",
        NOT_STARTED,
    );
}

fn check_local_rejection(test: &str, make_source: impl FnOnce(&Path)) {
    let Some(runtime) = runtime_for_test(test) else {
        return;
    };
    let source = runtime.join("source.png");
    make_source(&source);
    let dir = runtime.join("flea-raw");
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let sidecar = dir.join("pending.bgra");
    let seeded = b"pending pixels";
    fs::write(&sidecar, seeded).unwrap();

    let (mine, theirs) = fdpass::pair().unwrap();
    let jailed = Jailed {
        child: Command::new("sleep").arg("30").spawn().unwrap(),
        sandbox_pid: Arc::new(AtomicSandboxPid::empty_status()),
    };
    let worker = ImageWorkerLink::with_running_and_spawner(jailed, mine, None);
    let responder = std::thread::spawn(move || {
        let mut messages = 0;
        while let Some(job) = fdpass::recv(theirs.as_raw_fd()).unwrap() {
            messages += 1;
            fdpass::send_byte(&job.fds[2], FAILED).unwrap();
        }
        messages
    });

    let dispatch = within("packed local input rejection", move || {
        let request = Request {
            abs: &source,
            temp: &runtime.join("stamped.tmp"),
            key_uri: "file:///source.png",
            mtime: 42,
            final_path: &runtime.join("00112233445566778899aabbccddeeff.png"),
            source: None,
        };
        run_and_publish(&worker, &request, ImageFormat::Png)
    });
    assert_eq!(responder.join().unwrap(), 0);
    assert!(fs::read_dir(&dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".pak-")
    }));
    assert_eq!(fs::read(&sidecar).unwrap(), seeded);
    assert!(
        matches!(dispatch, Dispatch::WorkerReply(Some(Ran::NotStarted))),
        "packed local input rejection must report NotStarted"
    );
}

#[test]
fn packed_missing_input_stays_local() {
    check_local_rejection("packed_missing_input_stays_local", |_| {});
}

#[test]
fn packed_fifo_input_stays_local() {
    check_local_rejection("packed_fifo_input_stays_local", mkfifo);
}

#[test]
fn packed_gone_worker_skips_temp_allocation() {
    let Some(runtime) = runtime_for_test("packed_gone_worker_skips_temp_allocation") else {
        return;
    };
    let request = Request {
        abs: &runtime.join("source.png"),
        temp: &runtime.join("stamped.tmp"),
        key_uri: "file:///source.png",
        mtime: 42,
        final_path: &runtime.join("00112233445566778899aabbccddeeff.png"),
        source: None,
    };
    assert!(matches!(
        run_and_publish(&ImageWorkerLink::disabled(), &request, ImageFormat::Png),
        Dispatch::WorkerReply(None)
    ));
    assert!(!runtime.join("flea-raw").exists());
}

#[test]
fn packed_unavailable_codec_preserves_sidecar_and_worker() {
    check_worker_reply(
        "packed_unavailable_codec_preserves_sidecar_and_worker",
        flea::forkjail::NO_CODEC,
    );
}
