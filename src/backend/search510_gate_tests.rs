use super::*;
use crate::backend::testdir::TestDir;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn search_510_gate_cancels_while_busy_and_coalesces_walk_ticks() {
    for command in ["searchcancel", "searchclose", "quit"] {
        let root = TestDir::new("search-510-gate");
        let scope = root.path().to_str().unwrap();
        let session = Session::open_sync(scope, scope, false);
        session.walk_done.store(false, Ordering::Relaxed);
        let cancel = session.probes.cancel.clone();
        let (events, _received) = super::super::events::channel();
        let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
        st.search_session = Some(session);
        let tb = Tables::load();
        let (results, _done) = channel();
        let pool = Pool::new(1, results, root.dir("thumbs"), std::sync::Arc::clone(&tb.aliases), std::sync::Arc::clone(&tb.thumbs));
        let (tx, jobs) = sync_channel(1);
        let (done, rx) = channel();
        let worker = Worker { tx, rx, handle: std::thread::spawn(|| {}) };
        let mut gate = Gate::default();
        gate.worker = Some(worker);
        let mut out = Vec::new();
        let mut buffered = VecDeque::new();
        let route = |gate: &mut Gate, event, st: &mut State, out: &mut Vec<u8>, buffered: &mut VecDeque<Event>| {
            assert!(gate.route(event, st, out, &tb, &pool, &events, buffered, false).is_none());
        };
        route(&mut gate, Event::Request(r#"{"c":"searchquery","query":"alpha","gen":1}"#.into()), &mut st, &mut out, &mut buffered);
        let (session, query) = jobs.try_recv().unwrap();
        assert!(gate.busy());
        for _ in 0..5 {
            route(&mut gate, Event::SearchWalked, &mut st, &mut out, &mut buffered);
        }
        route(&mut gate, Event::Request(r#"{"c":"window","start":0,"count":1}"#.into()), &mut st, &mut out, &mut buffered);
        route(&mut gate, Event::Request(format!(r#"{{"c":"{command}"}}"#)), &mut st, &mut out, &mut buffered);
        let immediate = cancel.load(Ordering::Relaxed);
        let pending = gate.waiting.iter().filter(|event| matches!(event, Event::SearchWalked)).count();
        assert_eq!((immediate, pending), (true, 1), "{command} must cancel immediately with only one tick queued");

        assert!(done.send(execute(session, query, &events)).is_ok());
        route(&mut gate, Event::SearchReady, &mut st, &mut out, &mut buffered);
        let Some(Event::Request(first)) = buffered.pop_front() else { panic!("window must replay before progress") };
        assert_eq!(crate::json::field_str(&first, "c").as_deref(), Some("window"));
        let Some(Event::Request(second)) = buffered.pop_front() else { panic!("control request must replay before progress") };
        assert_eq!(crate::json::field_str(&second, "c").as_deref(), Some(command));
        assert!(matches!(buffered.pop_front(), Some(Event::SearchWalked)));
        assert!(buffered.is_empty());

        let mut session = st.search_session.take().unwrap();
        if command == "searchcancel" {
            session.walk_done.store(true, Ordering::Release);
            assert!(session.cancel_walk().is_some(), "replay reports cancellation even if the walker already exited");
            assert!(session.cancel_walk().is_none());
        }
        session.close();
    }
}

#[test]
fn search_510_busy_tag_query_lands_walk_and_buffered_patch() {
    const DEADLINE: Duration = Duration::from_secs(10);
    let root = TestDir::new("search-510-gate-landing");
    let scope = root.dir("scope");
    let old = root.file("scope/alpha.txt", "");
    crate::backend::tags::write_names(&old, &["Red".into()]).unwrap();
    let (events, received) = super::super::events::channel();
    let probes = Arc::new(super::super::searchwalk::WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_late_in("scope");
    let scope = scope.to_str().unwrap();
    let mut session = Session::open_async_with_probes(scope, scope, false, events.clone(), Arc::clone(&probes));
    parked.recv_timeout(DEADLINE).unwrap();
    // Feed the edit through the own-write path while the walk still holds the old directory snapshot.
    session.watch.take();
    let added = root.file("scope/alpha-new.txt", "");
    crate::backend::tags::write_names(&added, &["Red".into()]).unwrap();
    assert!(!session.patch_after_write(&added));
    assert_eq!(session.pending_patches.len(), 1);

    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    st.search_session = Some(session);
    let tb = Tables::load();
    let pool = Pool::idle();
    let (tx, jobs) = sync_channel(1);
    let (done, rx) = channel();
    let mut gate = Gate::default();
    gate.worker = Some(Worker { tx, rx, handle: std::thread::spawn(|| {}) });
    let mut out = Vec::new();
    let mut buffered = VecDeque::new();
    let route = |gate: &mut Gate, event, st: &mut State, out: &mut Vec<u8>, buffered: &mut VecDeque<Event>| {
        assert!(gate.route(event, st, out, &tb, &pool, &events, buffered, false).is_none());
    };
    let request = r#"{"c":"searchquery","query":"tag:red alpha","gen":1}"#;
    route(&mut gate, Event::Request(request.into()), &mut st, &mut out, &mut buffered);
    let (mut session, query) = jobs.try_recv().unwrap();
    assert!(gate.busy());
    super::super::searchwalkhold::wait_landed(&received, DEADLINE);
    route(&mut gate, Event::SearchWalked, &mut st, &mut out, &mut buffered);

    release.send(()).unwrap();
    let started = Instant::now();
    while !probes.landing_sent.load(Ordering::Acquire) {
        assert!(started.elapsed() < DEADLINE, "the walk finishes while the gate is busy");
        std::thread::yield_now();
    }
    let walk_sent = received.try_iter().any(|event| matches!(event, Event::SearchWalked));
    if walk_sent {
        route(&mut gate, Event::SearchWalked, &mut st, &mut out, &mut buffered);
    }
    session.tags.hold_read();
    let mut reply = execute(session, query, &events);
    reply.session.tags.release_read();
    super::super::searchwalkhold::wait_landed(&received, DEADLINE);
    route(&mut gate, Event::SearchWalked, &mut st, &mut out, &mut buffered);

    assert!(done.send(reply).is_ok());
    route(&mut gate, Event::SearchReady, &mut st, &mut out, &mut buffered);
    let replay = buffered.pop_front().unwrap();
    assert!(matches!(replay, Event::SearchWalked));
    assert!(buffered.is_empty(), "the gate replays one wake for both landings");
    route(&mut gate, replay, &mut st, &mut out, &mut buffered);
    let (session, work) = jobs.try_recv().unwrap();
    assert_eq!(session.indexed(), 1, "only the walk's old snapshot is indexed");
    let landed = execute(session, work, &events);
    assert_eq!(landed.session.indexed(), 2, "the coalesced wake must apply the buffered edit");
    assert!(landed.session.pending_patches.is_empty());
    assert!(landed.session.announced && landed.session.handle.is_none());
    assert!(walk_sent, "the walker must send its final wake while progress is pending");
    let epoch = landed.session.index.lock().unwrap().epoch;
    let landed = execute(landed.session, Work::Walked, &events);
    assert_eq!(landed.session.index.lock().unwrap().epoch, epoch, "a replay cannot apply the patch twice");
    landed.session.close();
}
