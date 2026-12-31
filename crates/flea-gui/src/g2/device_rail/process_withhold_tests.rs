//! Withholding, nonblocking kill bounds, mid-spawn cancellation, and lock-across-signal proofs.
use super::*;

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
        let started = Instant::now();
        cancel.kill();
        let _ = done_tx.send(started.elapsed());
    });
    let elapsed = done_rx
        .recv_timeout(Duration::from_millis(250))
        .expect("Control::kill must never hang when child lock is held");
    drop(_held);
    killer.join().unwrap();
    assert!(
        elapsed < Duration::from_millis(200),
        "Control::kill exceeded bounded wait while child lock was held: {elapsed:?}"
    );
    assert!(handle.killed());
}

#[test]
fn l8_kill_retries_shortly_when_child_lock_is_contended_mid_spawn() {
    let mut command = Command::new("sleep");
    command.arg("30").stdin(Stdio::null()).process_group(0);
    let mut child = command.spawn().expect("sleep starts");
    let pid = child.id();

    let (handle, _send) = Handle::detached();
    let control = handle.control.clone();
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let publisher = std::thread::spawn(move || {
        let mut guard = control.child();
        let _ = locked_tx.send(());
        std::thread::sleep(Duration::from_millis(15));
        *guard = Some(pid);
    });
    locked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("publisher acquired child lock");

    handle.kill();
    publisher.join().unwrap();

    let started = Instant::now();
    let mut exited = false;
    while started.elapsed() < Duration::from_millis(500) {
        if child.try_wait().expect("try_wait").is_some() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if !exited {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert!(
        exited,
        "Control::kill must retry briefly across mid-spawn lock contention so the child is not orphaned"
    );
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
    let pid_file = root.join("pid");
    let script = format!("echo $$ > \"{}\"; exec sleep 30", pid_file.display());

    let (handle, send) = Handle::detached();
    let held = handle.control.child();
    let control = handle.control.clone();
    let worker = std::thread::spawn(move || {
        run(Job::plain(&["sh", "-c", &script]), &control, &send);
    });

    // Wait until the child has actually spawned while the worker is blocked waiting on `control.child()`.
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

    // Cancel while the lock is held, then release the lock so the worker hits its post-spawn check.
    let cancel = handle.cancel();
    let killer = std::thread::spawn(move || cancel.kill());
    std::thread::sleep(Duration::from_millis(5));
    drop(held);
    killer.join().unwrap();
    worker.join().unwrap();

    let mut exited = None;
    while let Ok(event) = handle.events.try_recv() {
        if let Event::Exited(outcome) = event {
            exited = Some(outcome);
        }
    }
    assert_eq!(exited.map(|o| o.code), Some(-1));
    // SAFETY: kill(pid, 0) checks liveness only and sends no signal.
    let alive = unsafe { kill(pid, 0) == 0 };
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let _ = std::fs::remove_dir_all(&root);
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
