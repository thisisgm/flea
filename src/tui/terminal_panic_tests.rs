use super::*;

fn at(transcript: &[u8], needle: &[u8]) -> Option<usize> {
    transcript.windows(needle.len()).position(|bytes| bytes == needle)
}

#[test]
fn a_panic_reports_on_the_shells_screen_in_its_own_mode() {
    let dir = TestDir::new("panic-screen");
    let mut session = suspension::Session::start(dir.path(), "panic", None);
    let status = session.finish();
    let text = String::from_utf8_lossy(&session.transcript).into_owned();
    assert!(!status.success(), "{text}");
    let left = at(&session.transcript, LEAVE).expect("the screen was left");
    let report = at(&session.transcript, b"the interface broke").expect("the report printed");
    assert!(left < report, "the report follows the alternate screen: {text}");
    let leaves = session.transcript.windows(LEAVE.len()).filter(|bytes| *bytes == LEAVE).count();
    assert_eq!(leaves, 1, "Drop never leaves the screen twice: {text}");
    assert_eq!(suspension::mode(&session.slave), session.saved);
}

#[test]
fn a_worker_threads_panic_waits_for_the_shells_screen() {
    let dir = TestDir::new("panic-worker");
    let mut session = suspension::Session::start(dir.path(), "worker-panic", None);
    session.read_until(b"REVIEW_READY");
    session.read_until(b"WORKER_ENDED");
    assert!(at(&session.transcript, b"a worker broke").is_none(), "the live screen stays clean");
    session.signal(SIGTERM);
    let status = session.finish();
    let text = String::from_utf8_lossy(&session.transcript).into_owned();
    assert!(status.success(), "{text}");
    let left = at(&session.transcript, LEAVE).expect("the screen was left");
    assert!(at(&session.transcript, b"a worker broke").is_some_and(|report| left < report), "{text}");
    assert_eq!(suspension::mode(&session.slave), session.saved);
}
