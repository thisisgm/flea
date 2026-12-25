use super::*;
use crate::{backend::testdir::TestDir, json::escape};

struct Harness {
    tb: Tables,
    events: crate::backend::events::Sender<Event>,
    replies: Receiver<Event>,
    st: State,
    watch: Watch,
    peeks: PeekWatch,
    fsinfo: FsInfo,
    poller: crate::backend::watchpoll::Poller,
    gate: Gate,
    pool: Pool,
    cache: Cache,
    ops: Ops,
    flash: flashslot::Ctx,
}

impl Harness {
    fn new(root: &TestDir, forward_flash: bool) -> (Self, Option<Receiver<flashslot::FlashMsg>>) {
        let tb = Tables::load();
        let (events, replies) = crate::backend::events::channel();
        let st = State::new(crate::backend::dirsizeworker::Worker::new(events.clone()));
        let watch = Watch::start(events.clone());
        let peeks = PeekWatch::start(events.clone());
        let fsinfo = FsInfo::new(events.clone());
        let poller = crate::backend::watchpoll::Poller::new(events.clone());
        let gate = Gate::new(events.clone());
        let pool = Pool::lazy(|| 1, &tb, root.dir("cache"), events.clone());
        let cache = Cache::at(root.dir("cache"));
        let (op_tx, _ops) = channel();
        let ops = Ops::new(op_tx);
        let (flash_tx, flash_rx) = channel();
        let flash = flashslot::Ctx::new(flash_tx);
        let kept_rx = if forward_flash {
            flashslot::spawn_forwarder(flash_rx, events.clone());
            None
        } else {
            Some(flash_rx)
        };
        (
            Self {
                tb,
                events,
                replies,
                st,
                watch,
                peeks,
                fsinfo,
                poller,
                gate,
                pool,
                cache,
                ops,
                flash,
            },
            kept_rx,
        )
    }

    fn send(&mut self, out: &mut Vec<u8>, line: &str) -> Control {
        handle_line(
            line,
            out,
            &mut self.st,
            RequestContext {
                tb: &self.tb,
                pool: &self.pool,
                cache: &self.cache,
                ops: &mut self.ops,
                flash: &mut self.flash,
                watch: &mut self.watch,
                peeks: &mut self.peeks,
                fsinfo: &mut self.fsinfo,
                poller: &self.poller,
                loop_tx: &self.events,
                gate: &mut self.gate,
            },
        )
    }

    fn drain(&mut self, out: &mut Vec<u8>) {
        drain(
            out,
            &mut self.st,
            &mut self.ops,
            &mut self.flash,
            &self.replies,
            &self.pool,
            &self.cache,
        );
    }
}

fn ask_line(path: &Path) -> String {
    format!(
        r#"{{"c":"flashimage","path":"{}"}}"#,
        escape(path.to_str().unwrap())
    )
}

// A held flashimage probe must not hold a list of another folder, and a newer flashimage replaces a queued one.
#[test]
fn a_held_flashimage_probe_never_holds_list_and_replaces_queued() {
    let root = TestDir::new("flashimage-off-loop");
    let other = root.dir("other");
    std::fs::write(other.join("a.txt"), b"ok").unwrap();
    let (mut h, flash_rx) = Harness::new(&root, false);
    let flash_rx = flash_rx.unwrap();
    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let wait = Duration::from_secs(5);
    let first = root.path().join("first.zip").to_string_lossy().into_owned();
    let first_match = first.clone();
    let tx = h.flash.tx.clone();
    h.flash.set_probe_worker(mailbox::Worker::start(1, move |path: String| {
        started_tx.send(path.clone()).unwrap();
        if path == first_match {
            release_rx.recv_timeout(wait).unwrap();
        }
        let line = flashop::probe_line(&path);
        let _ = tx.send(flashslot::FlashMsg::probe(line));
    }));

    let mut out = Vec::new();
    assert!(h.send(&mut out, &ask_line(&root.path().join("first.zip"))) == Control::Continue);
    assert!(out.is_empty(), "flashimage must leave the request loop");
    assert_eq!(started_rx.recv_timeout(wait).unwrap(), first);

    // Queue three more while first.zip is held: middle ones are replaced before starting.
    assert!(h.send(&mut out, &ask_line(&root.path().join("middle1.zip"))) == Control::Continue);
    assert!(h.send(&mut out, &ask_line(&root.path().join("middle2.zip"))) == Control::Continue);
    assert!(h.send(&mut out, &ask_line(&root.path().join("last.zip"))) == Control::Continue);
    assert_eq!(h.flash.probes_out(), 2, "replaced probes do not inflate probes_out");

    // While first.zip is still held, listing another folder answers synchronously on the loop.
    let list_req = format!(
        r#"{{"c":"list","path":"{}","first":10}}"#,
        escape(other.to_str().unwrap())
    );
    assert!(h.send(&mut out, &list_req) == Control::Continue);
    let listed = String::from_utf8_lossy(&out);
    assert!(
        listed.contains(r#""t":"listed""#) && listed.contains("a.txt"),
        "a held probe must not block list of another folder: {listed}"
    );

    release_tx.send(()).unwrap();
    let last = root.path().join("last.zip").to_string_lossy().into_owned();
    assert_eq!(started_rx.recv_timeout(wait).unwrap(), last);
    let r1 = flash_rx.recv_timeout(wait).unwrap();
    let r2 = flash_rx.recv_timeout(wait).unwrap();
    assert!(r1.line.contains("first.zip") && r2.line.contains("last.zip"));
    assert!(
        started_rx.try_recv().is_err(),
        "replaced middle probes never started"
    );
}

// B1 regression: flashimage followed immediately by quit flushes its reply cleanly before exit.
#[test]
fn flashimage_then_quit_flushes_reply_before_exit() {
    let root = TestDir::new("flashimage-quit-drain");
    let img = root.path().join("disk.img");
    std::fs::write(&img, vec![0x5Au8; 4096]).unwrap();
    let (mut h, _) = Harness::new(&root, true);
    let mut out = Vec::new();
    assert!(h.send(&mut out, &ask_line(&img)) == Control::Continue);
    assert!(h.send(&mut out, r#"{"c":"quit"}"#) == Control::Quit);
    assert!(out.is_empty(), "reply arrives through drain, not synchronously");

    h.drain(&mut out);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains(r#""t":"flashimage""#)
            && text.contains("disk.img")
            && text.contains(r#""kind":"img""#)
            && text.contains(r#""bytes":4096"#),
        "drain must flush flashimage reply before quit: {text}"
    );
    assert_eq!(h.flash.probes_out(), 0, "drained probe clears probes_out");
}

// B1 regression: a replaced queued probe must not make quit wait for the probe deadline after live probes finish.
#[test]
fn replaced_probe_before_quit_does_not_hang_drain() {
    let root = TestDir::new("flashimage-quit-replaced");
    let first = root.path().join("first.img");
    let middle = root.path().join("middle.img");
    let last = root.path().join("last.img");
    for p in [&first, &middle, &last] {
        std::fs::write(p, [1u8; 512]).unwrap();
    }
    let (mut h, _) = Harness::new(&root, true);
    h.flash.set_probe_drain_limit(Duration::from_secs(5));
    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let wait = Duration::from_secs(5);
    let first_str = first.to_string_lossy().into_owned();
    let first_match = first_str.clone();
    let tx = h.flash.tx.clone();
    h.flash.set_probe_worker(mailbox::Worker::start(1, move |path: String| {
        started_tx.send(path.clone()).unwrap();
        if path == first_match {
            release_rx.recv_timeout(wait).unwrap();
        }
        let line = flashop::probe_line(&path);
        let _ = tx.send(flashslot::FlashMsg::probe(line));
    }));

    let mut out = Vec::new();
    assert!(h.send(&mut out, &ask_line(&first)) == Control::Continue);
    assert_eq!(started_rx.recv_timeout(wait).unwrap(), first_str);
    assert!(h.send(&mut out, &ask_line(&middle)) == Control::Continue);
    assert!(h.send(&mut out, &ask_line(&last)) == Control::Continue);
    assert!(h.send(&mut out, r#"{"c":"quit"}"#) == Control::Quit);

    release_tx.send(()).unwrap();
    let started = Instant::now();
    h.drain(&mut out);
    let elapsed = started.elapsed();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("first.img") && text.contains("last.img"), "{text}");
    assert!(!text.contains("middle.img"), "replaced probe never ran: {text}");
    assert_eq!(h.flash.probes_out(), 0);
    assert!(
        elapsed < Duration::from_secs(2),
        "drain must exit as soon as live probes finish, took {elapsed:?}"
    );
}

// B1 regression: a hung remote flashimage probe must not hold quit for DRAIN_LIMIT.
#[test]
fn hung_flashimage_probe_bounds_quit_drain() {
    let root = TestDir::new("flashimage-quit-hung");
    let hung = root.path().join("hung.zip");
    let (mut h, _) = Harness::new(&root, true);
    let bound = Duration::from_millis(120);
    h.flash.set_probe_drain_limit(bound);
    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let wait = Duration::from_secs(5);
    h.flash.set_probe_worker(mailbox::Worker::start(1, move |path: String| {
        let _ = started_tx.send(path);
        let _ = release_rx.recv_timeout(wait);
    }));

    let mut out = Vec::new();
    assert!(h.send(&mut out, &ask_line(&hung)) == Control::Continue);
    assert!(started_rx.recv_timeout(wait).is_ok());
    assert!(h.send(&mut out, r#"{"c":"quit"}"#) == Control::Quit);

    let started = Instant::now();
    h.drain(&mut out);
    let elapsed = started.elapsed();
    let _ = release_tx.send(());
    assert!(
        elapsed < Duration::from_secs(2),
        "hung probe must be bounded well below DRAIN_LIMIT, took {elapsed:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(80),
        "drain waited for the probe bound before giving up, took {elapsed:?}"
    );
    assert_eq!(h.flash.probes_out(), 1, "unanswered hung probe stays counted");
}
