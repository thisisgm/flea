use super::*;
use crate::backend::testdir::TestDir;
use crate::clip::protocol::{DISPLAY, DISPLAY_GET_REGISTRY, DISPLAY_SYNC};
use crate::clip::wire::Conn;
use crate::json::field_str;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

// Hang bounds for handshakes that must arrive, never durations the code under test is held to.
const TEST_WATCHDOG: Duration = Duration::from_secs(5);
const TEST_HOLD_WATCHDOG: Duration = Duration::from_secs(10);
const TEST_WAIT_MS: u32 = 5000;

fn clip_line(message: OpMsg) -> String {
    let OpMsg::Meta { line } = message else {
        panic!("a clip line")
    };
    line
}

// A silent compositor for the clear path: it signals the handshake, then holds the stream open until released.
fn fake_compositor(tag: &str) -> (TestDir, PathBuf, Receiver<()>, Sender<()>, JoinHandle<()>) {
    let dir = TestDir::new(tag);
    let sock = dir.join("fake-hung");
    let listener = UnixListener::bind(&sock).unwrap();
    let (accepted_tx, accepted) = channel();
    let (release_tx, release) = channel();
    let worker = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut conn = Conn::over(OwnedFd::from(stream));
        // Both handshake requests are read, so closing later ends the stream cleanly, never with a reset.
        for opcode in [DISPLAY_GET_REGISTRY, DISPLAY_SYNC] {
            let event = conn
                .next_raw(TEST_WAIT_MS)
                .unwrap()
                .expect("a handshake request");
            assert_eq!((event.sender, event.opcode), (DISPLAY, opcode));
        }
        accepted_tx.send(()).unwrap();
        // The accepted stream stays open and silent until the test lets go of it.
        release.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
    });
    (dir, sock, accepted, release_tx, worker)
}

#[test]
fn a_request_runs_beside_the_loop_that_made_it() {
    let (replies, result) = channel();
    let (entered, running) = channel();
    let (release, proceed) = channel();
    beside(replies, move || {
        entered.send(()).unwrap();
        proceed.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
        reply::reply_clear(Ok(false))
    });
    // The work is parked until released here, so a call that ran it inline would never reach this line.
    running.recv_timeout(TEST_WATCHDOG).unwrap();
    release.send(()).unwrap();
    assert_eq!(
        field_str(
            &clip_line(result.recv_timeout(TEST_WATCHDOG).unwrap()),
            "op"
        )
        .as_deref(),
        Some("clear")
    );
}

#[test]
fn a_silent_set_owner_never_holds_the_request_loop_and_still_refuses() {
    let queue = SetQueue::new();
    let dir = TestDir::new("clip-set-silent");
    let script = dir.script(
        "owner",
        "#!/bin/sh\ncat >/dev/null\nprintf 'payload-read\\n'\nexec tail -f /dev/null\n",
    );
    let (replies, result) = channel();
    let (entered, running) = channel();
    let (release, proceed) = channel();
    let (returned, free) = channel();
    let caller = std::thread::spawn(move || {
        queue.start(replies, move || {
            own::spawn_owner_with(&script, "copy", &["/tmp/a".into()], |rx| {
                let read = rx.recv_timeout(TEST_WATCHDOG).unwrap();
                assert_eq!(read.1.trim_end(), "payload-read");
                entered.send(()).unwrap();
                proceed.recv_timeout(TEST_HOLD_WATCHDOG).unwrap();
                Err(RecvTimeoutError::Timeout)
            })
        });
        returned.send(()).unwrap();
    });
    running.recv_timeout(TEST_WATCHDOG).unwrap();
    let request_returned = free.recv_timeout(TEST_WATCHDOG);
    release.send(()).ok();
    caller.join().unwrap();
    assert!(
        request_returned.is_ok(),
        "request_set must return while the silent owner is still awaiting ready"
    );
    let line = clip_line(result.recv_timeout(TEST_WATCHDOG).unwrap());
    assert!(line.contains(r#""ok":false"#));
    assert!(line.contains("the clipboard owner did not answer"));
}

#[test]
fn a_hung_compositor_gets_a_refusal_once_it_lets_go() {
    let (_dir, sock, accepted, release, compositor) = fake_compositor("clip-clear-hang");
    let queue = SetQueue::new();
    let (replies, result) = channel();
    queue.clear(replies, move || {
        clear_line("", &["/tmp/a.txt".to_string()], Some(&sock))
    });
    accepted.recv_timeout(TEST_WATCHDOG).unwrap();
    release.send(()).unwrap();
    let line = clip_line(result.recv_timeout(TEST_WATCHDOG).unwrap());
    compositor.join().unwrap();
    assert!(line.contains(r#""ok":false"#), "{}", line);
    assert_eq!(
        field_str(&line, "error").as_deref(),
        Some("the compositor closed the connection")
    );
}

#[test]
fn a_watch_starts_once_and_the_second_is_silent() {
    use crate::backend::{
        dirsizeworker::Worker,
        listing::Listing,
        state::{Held, State},
    };
    // A socket nobody listens on, so the thread ends after one honest error line and the channel closes with it.
    let dir = TestDir::new("clip-watch-no-compositor");
    let missing = dir.join("no-compositor");
    let (tx, rx) = channel();
    let (events, _events) = crate::backend::events::channel();
    // Exhaustive construction pins that the backend retains no clipboard report state.
    let mut state = State {
        outline: Default::default(),
        contents: Default::default(),
        git: None,
        metadata: Default::default(),
        peeks_out: 0,
        listing: Listing::new(),
        filter_memo: Default::default(),
        base: Default::default(),
        asked: Vec::new(),
        thumb_mtimes: Default::default(),
        thumb_replies: Default::default(),
        trash_asked: Vec::new(),
        outstanding: 0,
        deferred: Default::default(),
        window_meta: Default::default(),
        dirsizes: Default::default(),
        dircounts: Default::default(),
        dircount_mode: crate::backend::proto::dircount::DirSizeMode::Items { hidden: false },
        dirsize_queue: Vec::new(),
        dircount_queue: Vec::new(),
        dirsize_worker: Worker::new(events),
        settled: Default::default(),
        size_arming: Default::default(),
        search: None,
        search_session: None,
        search_remap: Default::default(),
        search_reported: std::time::Instant::now(),
        generation: 0,
        own_writes: 0,
        held: Held::List,
        clip_watching: false,
        nearby: Default::default(),
    };
    request_watch(tx.clone(), &mut state.clip_watching, Some(missing.clone()));
    assert!(state.clip_watching);
    request_watch(tx, &mut state.clip_watching, Some(missing.clone()));
    let mut lines = 0;
    for m in rx.iter() {
        let line = clip_line(m);
        assert!(line.contains(r#""op":"changed""#));
        assert!(
            line.contains(&missing.display().to_string()),
            "the error names the socket the request passed: {}",
            line
        );
        lines += 1;
    }
    assert_eq!(lines, 1, "one watcher means one error line, never two");
}

#[path = "clipreq_queue_tests.rs"]
mod queue_tests;
