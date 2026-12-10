use super::Session;
use crate::backend::tagreadprobe::Hold;
use crate::backend::{dirsizeworker, events, run::close_search_session, state::State};
use crate::backend::{searchwalk::WalkProbes, searchwalkhold::wait_walk_landed, testdir::TestDir};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(30);

fn record_trim(session: &Session) -> mpsc::Receiver<bool> {
    let sentinel = Arc::new(());
    let dropped = Arc::downgrade(&sentinel);
    // This sentinel drops after the index's slabs and before its trim guard.
    session.index.lock().unwrap().drop_probe = Some(sentinel);
    let history = session.history.drop_probe.as_ref().map(Arc::downgrade);
    let (tx, rx) = mpsc::channel();
    *session.probes.close_trim.lock().unwrap() = Some(Box::new(move || {
        let _ = tx.send(
            dropped.upgrade().is_none()
                && history
                    .as_ref()
                    .is_none_or(|probe| probe.upgrade().is_none()),
        );
    }));
    rx
}

fn close(session: Session, events: events::Sender<events::Event>) {
    let mut state = State::new(dirsizeworker::Worker::new(events));
    let probes = Arc::clone(&session.probes);
    state.search_session = Some(session);
    flea::heap::with_give_back_probe(
        move || probes.observe_close_trim(),
        || close_search_session(&mut state),
    );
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
fn search_close_trims_after_the_detached_tag_worker_drops_the_index() {
    let fixture = TestDir::new("search-tag-trim");
    fixture.isolated_file("root.txt", "");
    let root = fixture.path().to_str().unwrap();
    let (events, _rx) = events::channel();
    let mut session = Session::open_async(root, root, false, events.clone());
    session.join_walk();
    assert!(session.indexed() > 0);
    let trims = record_trim(&session);
    let hold = Hold::new(fixture.path().to_path_buf());
    assert!(session.query(1, "tag:red", 1).unwrap().walking);
    hold.wait();

    let (closed, wait_closed) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        close(session, events);
        closed.send(()).unwrap();
    });
    wait_closed
        .recv_timeout(DEADLINE)
        .expect("close returns with the tag read still parked");
    assert_eq!(
        trims.try_recv(),
        Err(mpsc::TryRecvError::Empty),
        "trim must wait for the parked tag worker to drop its index"
    );
    hold.release();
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
    let mut session = Session::open_async(root, root, false, events.clone());
    wait_walk_landed(&rx, &session, DEADLINE, |_| false);
    session.query(1, "ro", 1).unwrap();
    session.query(2, "roo", 1).unwrap();
    assert!(!session.history.is_empty());
    session.history.drop_probe = Some(Arc::new(()));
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

#[test]
fn search_close_trims_after_a_compacted_index_drops() {
    let fixture = TestDir::new("search-compacted-trim");
    fixture.isolated_file("root.txt", "");
    let root = fixture.path().to_str().unwrap();
    let (events, _rx) = events::channel();
    let mut session = Session::open_async(root, root, false, events.clone());
    session.join_walk();
    let trims = record_trim(&session);

    // Rows absent from disk retire over 1 MiB of names when the root is patched.
    let suffix = "x".repeat(250);
    {
        let mut index = session.index.lock().unwrap();
        for row in 0..5000 {
            assert!(index.push(format!("{row:04}{suffix}"), false));
        }
    }
    assert!(session.patch(std::path::Path::new("")));
    assert_eq!(session.index.lock().unwrap().compactions, 1);
    assert_eq!(trims.try_recv(), Err(mpsc::TryRecvError::Empty));
    close(session, events);
    assert_eq!(
        trims.try_recv(),
        Ok(true),
        "compacted close trims after drop"
    );
    assert_eq!(trims.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

#[test]
fn search_close_drops_postings_before_trim() {
    let fixture = TestDir::new("search-postings-trim");
    let root = fixture.path().to_str().unwrap();
    let (events, _rx) = events::channel();
    let mut session = Session::open_async(root, root, false, events.clone());
    session.join_walk();
    let postings_dropped = {
        let mut index = session.index.lock().unwrap();
        for id in 0..2048 {
            assert!(index.push(format!("folder/{id:04}.txt"), false));
        }
        index.finish();
        index.track_postings_drop()
    };
    assert_eq!(session.query(1, "0234.txt", 16).unwrap().total, 1);
    let (tx, rx) = mpsc::channel();
    *session.probes.close_trim.lock().unwrap() = Some(Box::new(move || {
        tx.send(postings_dropped.upgrade().is_none()).unwrap();
    }));
    close(session, events);
    assert_eq!(rx.try_recv(), Ok(true));
}
