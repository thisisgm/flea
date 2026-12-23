//! Withholding is guaranteed only before input is handed off, independent of thread scheduling.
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
    let started = Instant::now();
    handle.kill();
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "Control::kill must never block the caller while child lock is held"
    );
    assert!(handle.killed());
}
