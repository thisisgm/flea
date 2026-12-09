use super::Session;
use crate::backend::{dirsizeworker, events, run::close_search_session, state::State};
use crate::backend::{searchwalk::WalkProbes, searchwalkhold::wait_walk_landed, testdir::TestDir};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(30);

fn record_trim(session: &Session) -> mpsc::Receiver<bool> {
    let sentinel = Arc::new(());
    let dropped = Arc::downgrade(&sentinel);
    // The last field drops after the index's slabs and buffers, even when its Arc count reaches zero earlier.
    session.index.lock().unwrap().drop_probe = Some(sentinel);
    let (tx, rx) = mpsc::channel();
    *session.probes.close_trim.lock().unwrap() = Some(Box::new(move || {
        let _ = tx.send(dropped.upgrade().is_none());
    }));
    rx
}

fn close(session: Session, events: events::Sender<events::Event>) {
    let mut state = State::new(dirsizeworker::Worker::new(events));
    state.search_session = Some(session);
    close_search_session(&mut state);
    assert!(state.search_session.is_none());
}

#[test]
fn search_close_trims_after_the_detached_walk_drops_the_index() {
    let fixture = TestDir::new("search-close-trim");
    fixture.dir("sub");
    fixture.isolated_file("root.txt", "");
    let root = fixture.path().to_str().unwrap();
    let (events, _rx) = events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(2);
    let session = Session::open_async_with_probes(root, root, false, events.clone(), probes);
    parked.recv_timeout(DEADLINE).expect("walk parks with rows");
    assert!(session.indexed() > 0);
    let trims = record_trim(&session);
    let (closed, wait_closed) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        close(session, events);
        closed.send(()).unwrap();
    });
    wait_closed
        .recv_timeout(DEADLINE)
        .expect("close returns with the walk still parked");
    assert_eq!(
        trims.try_recv(),
        Err(mpsc::TryRecvError::Empty),
        "trim must wait for the parked walk to drop its index"
    );
    release.send(()).unwrap();
    assert!(trims.recv_timeout(DEADLINE).expect("detached close trims"));
    assert_eq!(
        trims.recv_timeout(DEADLINE),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "detached close trims exactly once"
    );
    closer.join().unwrap();
}

#[test]
fn search_close_trims_after_a_settled_session_drops_the_index() {
    let fixture = TestDir::new("search-settled-trim");
    fixture.isolated_file("root.txt", "");
    let root = fixture.path().to_str().unwrap();
    let (events, rx) = events::channel();
    let session = Session::open_async(root, root, false, events.clone());
    wait_walk_landed(&rx, &session, DEADLINE, |_| false);
    assert!(session.indexed() > 0);
    let trims = record_trim(&session);
    close(session, events);
    assert_eq!(trims.try_recv(), Ok(true), "settled close trims after drop");
    assert_eq!(
        trims.recv_timeout(DEADLINE),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "settled close trims exactly once"
    );
}
