use super::*;
use crate::backend::opscancel::Live;
use crate::backend::wake::EFD_CLOEXEC;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

// Long enough for a loaded test host; a pass never waits for it.
const DEADLINE: Duration = Duration::from_secs(10);
// Requests per cycle test: a stray takeover in one of them under host load stays inside the slack below.
const CYCLES: usize = 200;

unsafe extern "C" {
    fn pipe2(fds: *mut i32, flags: i32) -> i32;
}

// Drop inbox before _input so the helper thread joins while its pipe fd is still open.
struct Rig {
    inbox: Inbox,
    rx: Receiver<Event>,
    writer: std::fs::File,
    _input: OwnedFd,
    live: Arc<Live>,
}

// The inbox over a pipe in place of fd 0, with the test thread as the loop.
fn rig() -> Rig {
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { pipe2(fds.as_mut_ptr(), EFD_CLOEXEC) }, 0);
    let (input, writer) = unsafe {
        (
            OwnedFd::from_raw_fd(fds[0]),
            std::fs::File::from(OwnedFd::from_raw_fd(fds[1])),
        )
    };
    let (tx, rx, pending) = open().expect("the doorbell and the timer open");
    let live = Arc::new(Live::new());
    let inbox = pending.start(input.as_raw_fd(), tx, Arc::clone(&live));
    Rig {
        inbox,
        rx,
        writer,
        _input: input,
        live,
    }
}

fn request(event: Option<Event>) -> String {
    match event {
        Some(Event::Request(line)) => line,
        _ => panic!("a request line reaches the loop as a request"),
    }
}

fn wait_for(flag: &AtomicBool) {
    let at = Instant::now();
    while !flag.load(Ordering::Relaxed) {
        assert!(at.elapsed() < DEADLINE, "the cancel reached its operation");
        std::thread::sleep(Duration::from_millis(1));
    }
}

// The request path: the loop reads each line itself, so the helper never wakes and never takes stdin over.
#[test]
fn a_request_wakes_only_the_loop_that_answers_it() {
    let mut r = rig();
    for i in 0..CYCLES {
        writeln!(r.writer, "{{\"c\":\"ping\",\"i\":{i}}}").unwrap();
        assert_eq!(
            request(r.inbox.next(&r.rx)),
            format!("{{\"c\":\"ping\",\"i\":{i}}}")
        );
    }
    assert!(
        r.inbox.takeovers() * 10 <= CYCLES,
        "the helper took stdin over {} times in {CYCLES} answered requests",
        r.inbox.takeovers()
    );
}

// A send from another thread rings the doorbell while the loop sleeps, or lands before its last look; never lost either way.
#[test]
fn a_send_from_another_thread_always_wakes_the_sleeping_loop() {
    let mut r = rig();
    let tx = r.inbox.shared.tx.clone();
    let sender = std::thread::spawn(move || {
        for _ in 0..1000 {
            tx.send(Event::SearchReady).unwrap();
            std::thread::yield_now();
        }
    });
    for _ in 0..1000 {
        assert!(matches!(r.inbox.next(&r.rx), Some(Event::SearchReady)));
    }
    sender.join().unwrap();
}

// Issue 144: a held loop still cancels through the helper, preserves input order and takes stdin back when it sleeps.
#[test]
fn a_cancel_reaches_its_operation_while_the_loop_is_held() {
    let mut r = rig();
    let flag = Arc::new(AtomicBool::new(false));
    r.live.claim(4, &flag);
    writeln!(r.writer, "{{\"c\":\"list\",\"path\":\"/tmp\"}}").unwrap();
    writeln!(r.writer, "{{\"c\":\"transfercancel\",\"id\":4}}").unwrap();
    wait_for(&flag);
    assert_eq!(
        r.inbox.takeovers(),
        1,
        "the parked helper took stdin over once"
    );
    assert_eq!(
        request(r.inbox.next(&r.rx)),
        "{\"c\":\"list\",\"path\":\"/tmp\"}"
    );
    assert_eq!(
        request(r.inbox.next(&r.rx)),
        "{\"c\":\"transfercancel\",\"id\":4}"
    );
    for i in 0..CYCLES {
        writeln!(r.writer, "{{\"c\":\"ping\",\"i\":{i}}}").unwrap();
        assert_eq!(
            request(r.inbox.next(&r.rx)),
            format!("{{\"c\":\"ping\",\"i\":{i}}}")
        );
    }
    assert!(
        (r.inbox.takeovers() - 1) * 10 <= CYCLES,
        "the helper parked once the loop slept: {} takeovers",
        r.inbox.takeovers()
    );
}

// Search ticks never sleep, so the helper reads stdin for them, as the reader thread did.
#[test]
fn a_ticking_loop_hands_stdin_to_the_helper() {
    let mut r = rig();
    assert!(matches!(r.rx.try_recv(), Err(TryRecvError::Empty)));
    let flag = Arc::new(AtomicBool::new(false));
    r.live.claim(7, &flag);
    r.inbox.shared.disarm();
    r.inbox.hand_over();
    writeln!(r.writer, "{{\"c\":\"transfercancel\",\"id\":7}}").unwrap();
    wait_for(&flag);
    assert_eq!(
        request(r.rx.recv_timeout(DEADLINE).ok()),
        "{\"c\":\"transfercancel\",\"id\":7}"
    );
}

// The end of input is the close the reader thread sent, after the last whole line.
#[test]
fn the_end_of_input_closes_after_the_last_line() {
    let mut r = rig();
    write!(r.writer, "{{\"c\":\"ping\"}}\n{{\"c\":\"quit\"}}").unwrap();
    drop(r.writer);
    assert_eq!(request(r.inbox.next(&r.rx)), "{\"c\":\"ping\"}");
    assert_eq!(request(r.inbox.next(&r.rx)), "{\"c\":\"quit\"}");
    assert!(matches!(r.inbox.next(&r.rx), Some(Event::Closed)));
}

// Dropping an inbox joins its helper before the pipe closes, so a later pipe reusing that fd keeps its bytes.
#[test]
fn dropped_inboxes_never_read_a_reused_input_fd() {
    let mut rigs: Vec<Rig> = (0..8).map(|_| rig()).collect();
    let shared: Vec<_> = rigs.iter().map(|item| Arc::downgrade(&item.inbox.shared)).collect();
    for (index, item) in rigs.iter_mut().enumerate() {
        if index % 2 == 1 {
            item.inbox.hand_over();
        }
    }
    drop(rigs);
    assert!(
        shared.iter().all(|weak| weak.upgrade().is_none()),
        "dropping each inbox must join its helper thread and release Shared"
    );

    let mut pipes = Vec::with_capacity(8);
    for _ in 0..8 {
        let mut fds = [0i32; 2];
        // SAFETY: fds has space for two i32 descriptors, and pipe2 writes both on success.
        assert_eq!(unsafe { pipe2(fds.as_mut_ptr(), EFD_CLOEXEC) }, 0);
        // SAFETY: pipe2 succeeded above, so both fds are valid, uniquely owned, and wrapped once.
        let (reader, mut writer) = unsafe {
            (
                std::fs::File::from(OwnedFd::from_raw_fd(fds[0])),
                std::fs::File::from(OwnedFd::from_raw_fd(fds[1])),
            )
        };
        writeln!(writer, "intact").unwrap();
        drop(writer);
        pipes.push(reader);
    }

    std::thread::sleep(TAKEOVER + Duration::from_millis(30));

    for mut reader in pipes {
        let mut got = String::new();
        reader.read_to_string(&mut got).unwrap();
        assert_eq!(
            got, "intact\n",
            "a dropped inbox helper must not read from a reused pipe fd"
        );
    }
}
