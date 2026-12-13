use super::*;
use crate::backend::{extclass, wake::Counter};
use std::sync::{
    atomic::{AtomicI64, AtomicUsize},
    mpsc::{channel, Receiver, RecvTimeoutError},
};

const INTERVAL: Duration = Duration::from_millis(20);
const QUIET: Duration = Duration::from_millis(120);
const GUARD: Duration = Duration::from_secs(STAT_TIMEOUT_SECS);

fn poller(
    tx: Sender<Event>,
    classify: impl Fn(&Path) -> Option<&'static str> + Send + Sync + 'static,
    stat: impl Fn(&Path) -> i64 + Send + Sync + 'static,
) -> (Poller, Arc<Counter>) {
    let signal = Arc::new(Counter::open().unwrap());
    let mounts = Arc::clone(&signal);
    let poller = Poller::with_mounts(
        tx,
        Arc::new(classify),
        Arc::new(stat),
        INTERVAL,
        move || MountWatch::simulated(mounts),
    );
    (poller, signal)
}

fn finish_round(poller: &Poller) {
    let (send, done) = channel();
    poller.startup.change(|state| {
        state.settled = Some(send);
        true
    });
    done.recv_timeout(GUARD)
        .expect("post-update round finished");
}

fn assert_parked(classified: &Receiver<PathBuf>, stats: &Receiver<PathBuf>) {
    assert_eq!(
        classified.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout)
    );
    assert_eq!(stats.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
}

fn await_change(events: &Receiver<Event>, path: &Path) {
    assert!(matches!(events.recv_timeout(GUARD), Ok(Event::PollChanged(found)) if found == path));
}

#[test]
fn local_registrations_park_and_drop_terminates_the_poller() {
    let (tx, _rx) = crate::backend::events::channel();
    let (seen, classified) = channel();
    let (statted, stats) = channel();
    let (poller, _mounts) = poller(
        tx,
        move |path| {
            seen.send(path.to_path_buf()).ok();
            Some(if path.starts_with("/local") && !path.ends_with("remote") {
                ""
            } else {
                "network"
            })
        },
        move |path| {
            statted.send(path.to_path_buf()).ok();
            1
        },
    );
    let local = PathBuf::from("/local");
    let remote = PathBuf::from("/remote");
    let child = local.join("child");
    let remote_child = local.join("remote");

    poller.set(local.clone());
    assert_eq!(classified.recv_timeout(GUARD).unwrap(), local);
    assert_parked(&classified, &stats);

    for _ in 0..2 {
        poller.set_children([child.clone()]);
        assert_eq!(classified.recv_timeout(GUARD).unwrap(), child);
        assert_parked(&classified, &stats);
    }

    poller.set(remote.clone());
    assert_eq!(stats.recv_timeout(GUARD).unwrap(), remote);
    poller.set(local.clone());
    finish_round(&poller);
    // A completed post-update round means any earlier probe has finished sending.
    assert!(classified.try_iter().any(|path| path == local));
    stats.try_iter().for_each(drop);
    assert_parked(&classified, &stats);

    poller.set_children([remote_child.clone()]);
    assert_eq!(stats.recv_timeout(GUARD).unwrap(), remote_child);
    poller.set_children([]);
    finish_round(&poller);
    classified.try_iter().for_each(drop);
    stats.try_iter().for_each(drop);
    assert_parked(&classified, &stats);

    poller.set(remote.clone());
    assert_eq!(stats.recv_timeout(GUARD).unwrap(), remote);
    poller.clear();
    finish_round(&poller);
    classified.try_iter().for_each(drop);
    stats.try_iter().for_each(drop);
    assert_parked(&classified, &stats);

    drop(poller);
    assert_eq!(
        classified.recv_timeout(GUARD),
        Err(RecvTimeoutError::Disconnected)
    );
    assert_eq!(
        stats.recv_timeout(GUARD),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn a_mount_notification_reclassifies_a_parked_local_root() {
    let (tx, events) = crate::backend::events::channel();
    let remote = Arc::new(AtomicBool::new(false));
    let (seen, classified) = channel();
    let (statted, stats) = channel();
    let mtime = AtomicI64::new(1);
    let (poller, mounts) = poller(
        tx,
        {
            let remote = Arc::clone(&remote);
            move |path| {
                seen.send(path.to_path_buf()).ok();
                Some(if remote.load(Ordering::Relaxed) {
                    "network"
                } else {
                    ""
                })
            }
        },
        move |path| {
            statted.send(path.to_path_buf()).ok();
            mtime.fetch_add(1, Ordering::Relaxed)
        },
    );
    let root = PathBuf::from("/overmount");
    poller.set(root.clone());
    assert_eq!(classified.recv_timeout(GUARD).unwrap(), root);
    assert_parked(&classified, &stats);
    remote.store(true, Ordering::Relaxed);
    mounts.ring();
    assert_eq!(stats.recv_timeout(GUARD).unwrap(), root);
    await_change(&events, &root);
}

#[test]
fn inconclusive_classification_retries_without_registration() {
    let (tx, events) = crate::backend::events::channel();
    let calls = AtomicUsize::new(0);
    let mtime = AtomicI64::new(1);
    let (poller, _mounts) = poller(
        tx,
        move |_| (calls.fetch_add(1, Ordering::Relaxed) > 0).then_some("network"),
        move |_| mtime.fetch_add(1, Ordering::Relaxed),
    );
    let root = PathBuf::from("/unknown");
    poller.set(root.clone());
    await_change(&events, &root);
}

#[test]
fn virtiofs_stays_active_on_a_valid_mount_table() {
    let dir = crate::backend::testdir::TestDir::new("watchpoll-virtiofs");
    let root = dir.path().canonicalize().unwrap();
    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n2 1 0:40 / {} rw - virtiofs shared rw\n",
        root.display()
    );
    let (tx, events) = crate::backend::events::channel();
    let mtime = AtomicI64::new(1);
    let (poller, _mounts) = poller(
        tx,
        move |path| extclass::watch::class_with(path, || Ok(body.clone())),
        move |_| mtime.fetch_add(1, Ordering::Relaxed),
    );
    poller.set(root.clone());
    await_change(&events, &root);
}

#[test]
fn retained_child_rejects_locality_from_the_previous_registration() {
    let (tx, events) = crate::backend::events::channel();
    let (entered, inside) = channel();
    let (release, gate) = channel();
    let gate = Mutex::new(gate);
    let calls = AtomicUsize::new(0);
    let (statted, stats) = channel();
    let mtime = AtomicI64::new(1);
    let (poller, _mounts) = poller(
        tx,
        move |path| {
            if !path.ends_with("child") {
                return Some("");
            }
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                entered.send(()).unwrap();
                gate.lock().unwrap().recv_timeout(GUARD).unwrap();
                Some("")
            } else {
                Some("network")
            }
        },
        move |path| {
            statted.send(path.to_path_buf()).ok();
            mtime.fetch_add(1, Ordering::Relaxed)
        },
    );
    let root = PathBuf::from("/local");
    let child = root.join("child");
    poller.set(root.clone());
    poller.set_children([child.clone()]);
    inside
        .recv_timeout(GUARD)
        .expect("first child classify entered");
    poller.set(root);
    poller.set_children([child.clone()]);
    release.send(()).unwrap();
    assert_eq!(
        stats
            .recv_timeout(GUARD)
            .expect("fresh child classify reached stat"),
        child
    );
    await_change(&events, &child);

    poller.set_children([]);
    finish_round(&poller);
    stats.try_iter().for_each(drop);
    events.try_iter().for_each(drop);
    assert_eq!(stats.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    assert!(matches!(
        events.recv_timeout(QUIET),
        Err(RecvTimeoutError::Timeout)
    ));
}
