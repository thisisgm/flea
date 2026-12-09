use super::*;
use crate::backend::testdir::TestDir;
use std::sync::atomic::Ordering;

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
