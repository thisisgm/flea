// ImageWorkerLink lifecycle tests: idle-exit respawn, bwrap teardown wait, generation guard, and FAILED truncation.
use super::*;
use crate::backend::testdir::TestDir;
use flea::forkjail::NOT_STARTED;
use std::io::Write;
use std::os::fd::FromRawFd;
use std::os::raw::c_int;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

const SHUT_RDWR: c_int = 2;

unsafe extern "C" {
    fn shutdown(fd: c_int, how: c_int) -> c_int;
}

// Parallel tests in this binary fork() without exec(), which duplicates live fds even with CLOEXEC.
// Severing a socket peer via shutdown() and unblocking `read _x` with a newline keep close/EOF instant.
fn sever(fd: &OwnedFd) {
    // SAFETY: `fd` is a live borrowed `OwnedFd` kept open for the duration of the call; `shutdown`
    // only marks the kernel socket endpoint closed and neither takes ownership nor touches memory.
    unsafe {
        shutdown(fd.as_raw_fd(), SHUT_RDWR);
    }
}

fn sever_reply(req: fdpass::Received) {
    if let Some(reply) = req.fds.get(2) {
        sever(reply);
    }
    drop(req);
}

fn release_gate(mut gate: std::process::ChildStdin) {
    let _ = gate.write_all(b"\n");
    drop(gate);
}

fn dummy_jailed(child: std::process::Child) -> crate::backend::jail::Jailed {
    crate::backend::jail::Jailed {
        child,
        sandbox_pid: Arc::new(crate::backend::jail::AtomicSandboxPid::pending()),
    }
}

fn spawn_gated_exit(delay_sec: Option<&str>) -> (std::process::Child, std::process::ChildStdin) {
    let script = match delay_sec {
        Some(d) => format!("read _x; sleep {d}; exit 0"),
        None => String::from("read _x; exit 0"),
    };
    let mut child = Command::new("sh")
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let gate = child.stdin.take().unwrap();
    (child, gate)
}

fn spawn_answering_worker(
    verdicts: Vec<u8>,
    handles: &Arc<StdMutex<Vec<std::thread::JoinHandle<()>>>>,
) -> (crate::backend::jail::Jailed, OwnedFd) {
    let (mine, theirs) = fdpass::pair().unwrap();
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let h = std::thread::spawn(move || {
        for verdict in verdicts {
            let Some(req) = fdpass::recv(theirs.as_raw_fd()).unwrap() else {
                break;
            };
            let reply = req.fds.into_iter().nth(2).expect("reply fd");
            let _ = fdpass::send_byte(&reply, verdict);
        }
    });
    handles.lock().unwrap().push(h);
    (dummy_jailed(child), mine)
}

#[test]
fn idle_exit_closed_and_epipe_respawn_with_delayed_child_exit() {
    let dir = TestDir::new("imgthumb-link-respawn");
    let input = dir.file("in.jpg", "jpeg-stub");

    // Case 1: Heard::Closed followed by a 300 ms delayed exit 0 (bwrap teardown on a busy machine).
    let handles: Arc<StdMutex<Vec<std::thread::JoinHandle<()>>>> = Arc::new(StdMutex::new(vec![]));
    let spawns = Arc::new(AtomicUsize::new(0));
    let (mine1, theirs1) = fdpass::pair().unwrap();
    let (child1, gate1) = spawn_gated_exit(Some("0.3"));
    let worker1 = std::thread::spawn(move || {
        let req = fdpass::recv(theirs1.as_raw_fd()).unwrap().expect("req1");
        sever_reply(req);
        release_gate(gate1);
    });
    let spawner_handles = Arc::clone(&handles);
    let spawner_count = Arc::clone(&spawns);
    let spawner: TestSpawner = Arc::new(move || {
        spawner_count.fetch_add(1, Ordering::SeqCst);
        Ok(spawn_answering_worker(vec![SUCCEEDED], &spawner_handles))
    });
    let link =
        ImageWorkerLink::with_running_and_spawner(dummy_jailed(child1), mine1, Some(spawner));
    let out1 = dir.file("out1.png", "");
    let ran = link.generate(
        &input,
        &out1,
        256,
        ImageFormat::Jpeg,
        Duration::from_secs(10),
    );
    worker1.join().unwrap();
    assert!(matches!(ran, Some(Ran::Succeeded)));
    assert!(link.is_running());
    assert_eq!(link.generation(), Some(2));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    drop(link);
    for h in handles.lock().unwrap().drain(..) {
        h.join().unwrap();
    }

    // Case 2: EPIPE in send() while bwrap still takes 300 ms to exit 0.
    let handles2: Arc<StdMutex<Vec<std::thread::JoinHandle<()>>>> = Arc::new(StdMutex::new(vec![]));
    let spawns2 = Arc::new(AtomicUsize::new(0));
    let (mine2, theirs2) = fdpass::pair().unwrap();
    sever(&theirs2);
    drop(theirs2);
    let (child2, gate2) = spawn_gated_exit(Some("0.3"));
    release_gate(gate2);
    let spawner_handles2 = Arc::clone(&handles2);
    let spawner_count2 = Arc::clone(&spawns2);
    let spawner2: TestSpawner = Arc::new(move || {
        spawner_count2.fetch_add(1, Ordering::SeqCst);
        Ok(spawn_answering_worker(vec![SUCCEEDED], &spawner_handles2))
    });
    let link2 =
        ImageWorkerLink::with_running_and_spawner(dummy_jailed(child2), mine2, Some(spawner2));
    let out2 = dir.file("out2.png", "");
    let ran2 = link2.generate(
        &input,
        &out2,
        256,
        ImageFormat::Jpeg,
        Duration::from_secs(10),
    );
    assert!(matches!(ran2, Some(Ran::Succeeded)));
    assert!(link2.is_running());
    assert_eq!(link2.generation(), Some(2));
    assert_eq!(spawns2.load(Ordering::SeqCst), 1);
    drop(link2);
    for h in handles2.lock().unwrap().drain(..) {
        h.join().unwrap();
    }
}

#[test]
fn concurrent_closed_at_idle_boundary_does_not_kill_respawned_worker() {
    let dir = TestDir::new("imgthumb-link-concurrent");
    let input = dir.file("in.jpg", "jpeg-stub");
    let out_a = dir.file("out_a.png", "");
    let out_b = dir.file("out_b.png", "");

    let handles: Arc<StdMutex<Vec<std::thread::JoinHandle<()>>>> = Arc::new(StdMutex::new(vec![]));
    let spawns = Arc::new(AtomicUsize::new(0));
    let (mine1, theirs1) = fdpass::pair().unwrap();
    let (child1, gate1) = spawn_gated_exit(Some("0.03"));
    // Hold both replies until both pool threads have sent to generation 1, then close both together.
    let worker1 = std::thread::spawn(move || {
        let req1 = fdpass::recv(theirs1.as_raw_fd()).unwrap().expect("req1");
        let req2 = fdpass::recv(theirs1.as_raw_fd()).unwrap().expect("req2");
        sever_reply(req1);
        sever_reply(req2);
        release_gate(gate1);
    });
    let spawner_handles = Arc::clone(&handles);
    let spawner_count = Arc::clone(&spawns);
    let spawner: TestSpawner = Arc::new(move || {
        spawner_count.fetch_add(1, Ordering::SeqCst);
        Ok(spawn_answering_worker(
            vec![SUCCEEDED, SUCCEEDED],
            &spawner_handles,
        ))
    });
    let link = Arc::new(ImageWorkerLink::with_running_and_spawner(
        dummy_jailed(child1),
        mine1,
        Some(spawner),
    ));

    let (l1, in1, o1) = (Arc::clone(&link), input.clone(), out_a);
    let (l2, in2, o2) = (Arc::clone(&link), input, out_b);
    let t1 = std::thread::spawn(move || {
        l1.generate(&in1, &o1, 256, ImageFormat::Jpeg, Duration::from_secs(10))
    });
    let t2 = std::thread::spawn(move || {
        l2.generate(&in2, &o2, 256, ImageFormat::Jpeg, Duration::from_secs(10))
    });
    worker1.join().unwrap();
    assert!(matches!(t1.join().unwrap(), Some(Ran::Succeeded)));
    assert!(matches!(t2.join().unwrap(), Some(Ran::Succeeded)));
    assert!(link.is_running());
    assert!(!link.is_gone());
    assert_eq!(link.generation(), Some(2));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    drop(link);
    for h in handles.lock().unwrap().drain(..) {
        h.join().unwrap();
    }
}

#[test]
fn failed_reply_truncates_output_and_keeps_worker_running() {
    let dir = TestDir::new("imgthumb-link-failed");
    let input = dir.file("in.jpg", "jpeg-stub");
    let output = dir.file("out.png", "");
    let (mine, theirs) = fdpass::pair().unwrap();
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let link = ImageWorkerLink::with_running_and_spawner(dummy_jailed(child), mine, None);
    let server = std::thread::spawn(move || {
        let req = fdpass::recv(theirs.as_raw_fd()).unwrap().expect("req");
        let mut fds = req.fds.into_iter();
        let _in_fd = fds.next().expect("in");
        let out_fd = fds.next().expect("out");
        let reply_fd = fds.next().expect("reply");
        // SAFETY: out_fd is a valid writable file descriptor received over SCM_RIGHTS.
        let mut out_file = unsafe { std::fs::File::from_raw_fd(out_fd.as_raw_fd()) };
        let _ = out_file.write_all(b"partial-bytes-before-refusal");
        std::mem::forget(out_file);
        fdpass::send_byte(&reply_fd, FAILED).unwrap();
    });
    let got = link.generate(
        &input,
        &output,
        256,
        ImageFormat::Jpeg,
        Duration::from_secs(10),
    );
    server.join().unwrap();
    assert!(got.is_none());
    assert_eq!(std::fs::metadata(&output).unwrap().len(), 0);
    assert!(link.is_running());
}

#[test]
fn stale_generation_machine_error_does_not_retire_newer_worker() {
    let dir = TestDir::new("imgthumb-link-stale");
    let input = dir.file("in.jpg", "jpeg-stub");
    let out_a = dir.file("out_a.png", "");
    let out_b = dir.file("out_b.png", "");

    let handles: Arc<StdMutex<Vec<std::thread::JoinHandle<()>>>> = Arc::new(StdMutex::new(vec![]));
    let (mine1, theirs1) = fdpass::pair().unwrap();
    let (child1, gate1) = spawn_gated_exit(None);
    let (gen2_ready_tx, gen2_ready_rx) = std::sync::mpsc::channel::<()>();
    let spawner_handles = Arc::clone(&handles);
    let spawner: TestSpawner = Arc::new(move || {
        let res = spawn_answering_worker(vec![SUCCEEDED], &spawner_handles);
        let _ = gen2_ready_tx.send(());
        Ok(res)
    });
    let link = Arc::new(ImageWorkerLink::with_running_and_spawner(
        dummy_jailed(child1),
        mine1,
        Some(spawner),
    ));
    let worker1 = std::thread::spawn(move || {
        let req1 = fdpass::recv(theirs1.as_raw_fd()).unwrap().expect("req1");
        let req2 = fdpass::recv(theirs1.as_raw_fd()).unwrap().expect("req2");
        // Sever req1 and exit gen 1 cleanly so Thread 1 respawns gen 2, then send stale NOT_STARTED to req2.
        sever_reply(req1);
        release_gate(gate1);
        gen2_ready_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("gen 2 spawned");
        let reply2 = req2.fds.into_iter().nth(2).expect("reply2");
        let _ = fdpass::send_byte(&reply2, NOT_STARTED);
    });
    let (l1, in1, o1) = (Arc::clone(&link), input.clone(), out_a);
    let (l2, in2, o2) = (Arc::clone(&link), input, out_b);
    let t1 = std::thread::spawn(move || {
        l1.generate(&in1, &o1, 256, ImageFormat::Jpeg, Duration::from_secs(10))
    });
    let t2 = std::thread::spawn(move || {
        l2.generate(&in2, &o2, 256, ImageFormat::Jpeg, Duration::from_secs(10))
    });
    worker1.join().unwrap();
    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();
    assert!(matches!(r1, Some(Ran::Succeeded)) || matches!(r2, Some(Ran::Succeeded)));
    assert!(r1.is_none() || r2.is_none());
    assert!(link.is_running());
    assert_eq!(link.generation(), Some(2));
    drop(link);
    for h in handles.lock().unwrap().drain(..) {
        h.join().unwrap();
    }
}

#[path = "link_reap_tests.rs"]
mod reap_tests;
