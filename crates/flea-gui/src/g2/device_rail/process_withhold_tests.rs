//! Withholding, nonblocking interactive kill, shutdown retry, synchronized post-spawn cancel, and lock-across-signal proofs.
use super::*;

struct ChildGuard(Option<std::process::Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn withheld_input_closes_stdin_empty() {
    let mut job = Job::plain(&["sh", "-c", "cat; echo done"]);
    job.stdin = Some(Secret::from_bytes(b"withheld-canary"));
    let (handle, send) = Handle::detached();
    handle.withhold_input();
    run(job, &handle.control, &send);
    assert!(matches!(handle.events.try_recv(), Ok(Event::Started)));
    let Event::Exited(outcome) = handle.events.try_recv().unwrap() else {
        panic!("the runner must report an exit");
    };
    assert_eq!(outcome.code, 0);
    assert_eq!(
        outcome.stdout, "done\n",
        "withholding closes stdin with empty EOF"
    );
    assert!(outcome.stderr.is_empty());
}

#[test]
fn l8_kill_returns_immediately_even_when_child_lock_is_held() {
    let (handle, _send) = Handle::detached();
    let _held = handle.control.child();
    let cancel = handle.cancel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let killer = std::thread::spawn(move || {
        cancel.kill();
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("Control::kill must complete while child lock is held");
    drop(_held);
    killer.join().unwrap();
    assert!(handle.killed());
}

#[test]
fn l8_interactive_kill_is_nonblocking_during_inflight_spawn() {
    let (handle, _send) = Handle::detached();
    let control = handle.control.clone();
    let spawn_guard = control.begin_spawn();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let killer = std::thread::spawn(move || {
        handle.kill();
        let _ = done_tx.send(handle);
    });
    let handle = done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("interactive Handle::kill must complete before spawn finishes");
    drop(spawn_guard);
    killer.join().unwrap();
    assert!(handle.killed());
}

#[test]
fn l8_kill_retries_shortly_when_child_lock_is_contended_mid_spawn() {
    let mut command = Command::new("sleep");
    command.arg("30").stdin(Stdio::null()).process_group(0);
    let mut child = ChildGuard(Some(command.spawn().expect("sleep starts")));
    let pid = child.0.as_ref().unwrap().id();

    let (handle, _send) = Handle::detached();
    let control = handle.control.clone();
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let publisher = std::thread::spawn(move || {
        let mut guard = control.child();
        let _ = locked_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(2));
        *guard = Some(pid);
    });
    locked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("publisher acquired child lock");

    assert!(
        !handle.try_kill_nonblocking(),
        "try_kill_nonblocking must report unsettled while child lock is contended"
    );
    assert!(handle.killed());

    let _ = release_tx.send(());
    let poll_started = Instant::now();
    let mut settled = false;
    while poll_started.elapsed() < Duration::from_secs(2) {
        if handle.try_kill_nonblocking() {
            settled = true;
            break;
        }
        std::thread::sleep(KILL_RETRY_SLICE);
    }
    publisher.join().unwrap();
    assert!(
        settled,
        "cooperative try_kill_nonblocking polling must settle once child lock is released"
    );

    let started = Instant::now();
    let mut exited = false;
    while started.elapsed() < Duration::from_secs(2) {
        if child
            .0
            .as_mut()
            .unwrap()
            .try_wait()
            .expect("try_wait")
            .is_some()
        {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        exited,
        "cooperative try_kill_nonblocking polling must kill the child published after lock contention"
    );
}

struct WorkerCleanupGuard<'a> {
    control: Arc<Control>,
    held: Option<std::sync::MutexGuard<'a, Option<u32>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl<'a> WorkerCleanupGuard<'a> {
    fn release_held(&mut self) {
        self.held.take();
    }

    fn join(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

impl Drop for WorkerCleanupGuard<'_> {
    fn drop(&mut self) {
        // Signals strictly through Control's synchronized child lock (zero signals once worker clears pid on reap).
        self.control.kill();
        self.held.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn l8_worker_kills_child_immediately_when_cancelled_during_spawn() {
    let output = Command::new("mktemp")
        .args(["-d", "/tmp/flea-l8-postspawn.XXXXXXXX"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    struct DirGuard(std::path::PathBuf);
    impl Drop for DirGuard {
        fn drop(&mut self) {
            if self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file() {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
    let _dir_guard = DirGuard(root.clone());

    let pid_file = root.join("pid");
    let script = format!("echo $$ > \"{}\"; exec sleep 30", pid_file.display());

    let (handle, send) = Handle::detached();
    let held_control = handle.control.clone();
    let held = held_control.child();
    let control = handle.control.clone();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        run(Job::plain(&["sh", "-c", &script]), &control, &send);
        let _ = done_tx.send(());
    });
    let mut cleanup = WorkerCleanupGuard {
        control: handle.control.clone(),
        held: Some(held),
        worker: Some(worker),
    };

    // Wait until the child has spawned while the worker is blocked waiting on `control.child()`.
    let started = Instant::now();
    let pid: i32 = loop {
        if let Ok(text) = std::fs::read_to_string(&pid_file)
            && let Ok(parsed) = text.trim().parse::<i32>()
        {
            break parsed;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "worker never spawned child"
        );
        std::thread::sleep(Duration::from_millis(10));
    };

    // Complete kill on a helper thread before releasing PID publication, proving nonblocking cancellation.
    let (kill_tx, kill_rx) = std::sync::mpsc::channel();
    let killer = std::thread::spawn(move || {
        handle.kill();
        let _ = kill_tx.send(handle);
    });
    let handle = kill_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("interactive kill must complete while PID publication is held");
    killer.join().unwrap();
    assert!(
        handle.killed(),
        "kill flag must be set before releasing PID publication"
    );

    cleanup.release_held();
    done_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("worker must exit promptly after post-spawn cancellation");
    cleanup.join();

    // Verify dropping the cleanup guard after worker reap emits zero further signals.
    let post_reap_signals = Arc::new(Mutex::new(Vec::new()));
    let recorded = post_reap_signals.clone();
    let _hook = set_signal_hook(move |signalled_pid| {
        recorded.lock().unwrap().push(signalled_pid);
    });
    drop(cleanup);
    assert!(
        post_reap_signals.lock().unwrap().is_empty(),
        "dropping test cleanup guard after worker reap must emit zero signals: {:?}",
        *post_reap_signals.lock().unwrap()
    );

    let mut events = Vec::new();
    while let Ok(event) = handle.events.try_recv() {
        events.push(event);
    }
    assert!(
        !events.iter().any(|event| matches!(event, Event::Started)),
        "post-spawn cancellation must exit immediately without emitting Event::Started: {events:?}"
    );
    assert_eq!(events.len(), 1, "expected sole Exited event: {events:?}");
    assert!(
        matches!(&events[0], Event::Exited(outcome) if outcome.code == -1),
        "expected Exited(-1), got {events:?}"
    );
    // SAFETY: kill(pid, 0) checks liveness only and sends no signal.
    let alive = unsafe { kill(pid, 0) == 0 };
    assert!(
        !alive,
        "post-spawn cancellation must terminate and reap the child process"
    );
}

#[test]
fn l8_kill_holds_child_lock_across_signal_callback() {
    let (handle, _send) = Handle::detached();
    *handle.control.child() = Some(42_424);
    let control = handle.control.clone();
    let observed = Arc::new(Mutex::new(None));
    let seen = observed.clone();
    let _hook = set_signal_hook(move |pid| {
        let blocked = matches!(
            control.child.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        );
        *seen.lock().unwrap() = Some((pid, blocked));
    });
    handle.kill();
    assert_eq!(
        *observed.lock().unwrap(),
        Some((42_424, true)),
        "child mutex must remain locked (WouldBlock on try_lock) across kill_group"
    );
}
