use super::*;

// A helper that answers is given the poller's own deadline, so a loaded host cannot turn it into a wedge; the wait ends as soon as it answers.
const ANSWERS: Duration = Duration::from_secs(STAT_TIMEOUT_SECS);
// A helper the test holds blocked never answers, so this only sets how long the test waits before calling it wedged.
const MISSES: Duration = Duration::from_millis(50);
// A gate the test holds is released at its end; this bound only ends a hold the test never released.
const HOLD: Duration = Duration::from_secs(30);

#[test]
fn tree_outline_remote_children_use_the_existing_poll_and_release_on_collapse() {
    use std::sync::atomic::AtomicI64;
    let (tx, rx) = super::super::events::channel();
    let path = PathBuf::from("/root/child");
    let child = Folder::new(path.clone());
    let child_mtime = Arc::new(AtomicI64::new(1));
    let class: Classify = Arc::new(|_, _| Some("network"));
    let stat: Stat = Arc::new({
        let child_mtime = Arc::clone(&child_mtime);
        move |_| child_mtime.load(Ordering::Relaxed)
    });
    let wedged = Wedged::default();
    let folders = std::slice::from_ref(&child);
    assert!(poll_round(folders, &wedged, &class, &stat, ANSWERS, &tx));
    assert!(rx.try_recv().is_err(), "the first round baselines silently");
    child_mtime.store(2, Ordering::Relaxed);
    assert!(poll_round(folders, &wedged, &class, &stat, ANSWERS, &tx));
    assert!(matches!(rx.try_recv(), Ok(Event::PollChanged(found)) if found == path));
    child.close();
    child_mtime.store(3, Ordering::Relaxed);
    assert!(!poll_round(folders, &wedged, &class, &stat, ANSWERS, &tx));
    assert!(
        rx.try_recv().is_err(),
        "a collapsed child is never polled again"
    );
}

#[test]
fn a_phone_or_network_class_is_polled_and_local_is_not() {
    // Sample input: each class through the gate the thread calls, never a literal against itself.
    assert!(polls("network"), "network polls");
    assert!(polls("phone"), "phone polls");
    assert!(!polls(""), "local never polls");
    assert!(!polls("usb"), "usb never polls");
    assert_eq!(POLL_SECS, 5, "the named interval stays five seconds");
}

#[test]
fn a_set_between_stat_and_apply_never_baselines_the_new_folder() {
    // Sample input: state (new, 0) with a stat of old at 6 drops and keeps (new, 0).
    let mut state = (PathBuf::from("/new"), 0i64);
    let old_mtime = 6i64;
    let send = apply(&mut state, Path::new("/old"), old_mtime);
    assert!(
        send.is_none(),
        "a stat for the old folder must not emit for the new one"
    );
    assert_eq!(
        state,
        (PathBuf::from("/new"), 0),
        "and it must not baseline the new folder with the old mtime"
    );
    let first = apply(&mut state, Path::new("/new"), 9);
    assert!(first.is_none(), "the new folder baselines silently");
    assert_eq!(state.1, 9);
    let second = apply(&mut state, Path::new("/new"), 10);
    assert_eq!(second, Some(PathBuf::from("/new")), "its next move emits");
}

#[test]
fn a_blocked_pair_times_out_while_a_fast_one_answers() {
    // Sample input: blocked stub past 50 ms answers None, instant stub answers Some(("network", 7)).
    let (_hold, gate) = std::sync::mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let network: Classify = Arc::new(|_, _| Some("network"));
    let blocked_stub: Arc<dyn Fn(&Path) -> i64 + Send + Sync> = Arc::new(move |_| {
        gate.lock().unwrap_or_else(|p| p.into_inner()).recv().ok();
        0
    });
    let blocked = classify_and_stat_under_deadline(
        Path::new("/dead"),
        Arc::clone(&network),
        blocked_stub,
        MISSES,
    );
    assert!(
        blocked.0.is_none(),
        "a dead server must time out rather than wedge polling"
    );
    assert!(
        !blocked.1.load(Ordering::Relaxed),
        "its helper is still out, so the mark must stay"
    );
    let fast_stub: Arc<dyn Fn(&Path) -> i64 + Send + Sync> = Arc::new(|_| 7);
    let fast = classify_and_stat_under_deadline(Path::new("/live"), network, fast_stub, ANSWERS);
    assert!(
        fast.0
            .is_some_and(|(class, mtime, _)| class == Some("network") && mtime == 7),
        "a live folder still answers under the poller's own deadline"
    );
    assert!(
        fast.1.load(Ordering::Relaxed),
        "a returned helper releases its mark to the TTL"
    );
}

#[test]
fn a_dead_share_is_skipped_while_a_later_folder_still_polls() {
    // Sample input: dead path wedged, live path open, so only the live stat runs.
    use std::sync::atomic::{AtomicUsize, Ordering};
    let stat_calls = Arc::new(AtomicUsize::new(0));
    let classify_calls = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = crate::backend::events::channel();
    let state = Arc::new(Mutex::new((PathBuf::new(), 0i64)));
    let wedged = Arc::new(Mutex::new(HashMap::new()));
    wedged.lock().unwrap().insert(
        PathBuf::from("/dead"),
        (Instant::now(), Arc::new(AtomicBool::new(false))),
    );
    *state.lock().unwrap() = (PathBuf::from("/live"), 0);
    let classify: Classify = Arc::new({
        let seen = Arc::clone(&classify_calls);
        move |_, _| {
            seen.fetch_add(1, Ordering::Relaxed);
            Some("network")
        }
    });
    let stat: Arc<dyn Fn(&Path) -> i64 + Send + Sync> = Arc::new({
        let seen = Arc::clone(&stat_calls);
        move |p| {
            seen.fetch_add(1, Ordering::Relaxed);
            assert_eq!(p, Path::new("/live"), "only the live path may reach stat");
            11
        }
    });
    poll_once(
        Path::new("/live"),
        &state,
        &wedged,
        &classify,
        &stat,
        ANSWERS,
        &tx,
    );
    assert_eq!(
        state.lock().unwrap().1,
        11,
        "the live folder baselines silently"
    );
    assert!(rx.try_recv().is_err(), "a baseline sends nothing");
    assert_eq!(
        stat_calls.load(Ordering::Relaxed),
        1,
        "the live path stats once"
    );
    // A helper the wedge failed to stop would answer or panic inside this deadline, so the counts below would see it.
    poll_once(
        Path::new("/dead"),
        &state,
        &wedged,
        &classify,
        &stat,
        ANSWERS,
        &tx,
    );
    assert_eq!(
        stat_calls.load(Ordering::Relaxed),
        1,
        "the wedged path never reaches stat"
    );
    assert_eq!(classify_calls.load(Ordering::Relaxed), 1, "nor classify");
}

#[test]
fn a_timed_out_stat_wedges_its_path_until_its_helper_returns() {
    // Sample input: stat held for /dead past a 50 ms deadline wedges /dead while /live still polls.
    use std::sync::atomic::{AtomicUsize, Ordering};
    let stat_calls = Arc::new(AtomicUsize::new(0));
    let (tx, _rx) = crate::backend::events::channel();
    let state = Arc::new(Mutex::new((PathBuf::new(), 0i64)));
    let wedged = Arc::new(Mutex::new(HashMap::new()));
    *state.lock().unwrap() = (PathBuf::from("/dead"), 0);
    let network: Classify = Arc::new(|_, _| Some("network"));
    let (entered, inside) = std::sync::mpsc::channel();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let stat: Arc<dyn Fn(&Path) -> i64 + Send + Sync> = Arc::new({
        let seen = Arc::clone(&stat_calls);
        move |p| {
            seen.fetch_add(1, Ordering::Relaxed);
            if p == Path::new("/dead") {
                let _ = entered.send(());
                // Held until the test ends, bounded so a regression that waits on it fails instead of hanging.
                let _ = gate
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .recv_timeout(HOLD);
                0
            } else {
                22
            }
        }
    });
    poll_once(
        Path::new("/dead"),
        &state,
        &wedged,
        &network,
        &stat,
        MISSES,
        &tx,
    );
    assert!(
        wedged.lock().unwrap().contains_key(&PathBuf::from("/dead")),
        "a timed-out path is wedged"
    );
    inside
        .recv_timeout(ANSWERS)
        .expect("the timed-out helper reaches its stat");
    // A second helper would reach its held stat inside this deadline, so the count below would see it.
    poll_once(
        Path::new("/dead"),
        &state,
        &wedged,
        &network,
        &stat,
        ANSWERS,
        &tx,
    );
    assert_eq!(
        stat_calls.load(Ordering::Relaxed),
        1,
        "a wedged path spawns no second helper"
    );
    *state.lock().unwrap() = (PathBuf::from("/live"), 0);
    poll_once(
        Path::new("/live"),
        &state,
        &wedged,
        &network,
        &stat,
        ANSWERS,
        &tx,
    );
    assert_eq!(
        state.lock().unwrap().1,
        22,
        "a later folder still polls past the wedge"
    );
    drop(release);
}

#[test]
fn a_blocked_classify_times_out_without_parking_later_folders() {
    // Sample input: classify held for /dead past a 50 ms deadline, instant for /live.
    use std::sync::atomic::{AtomicUsize, Ordering};
    let stat_calls = Arc::new(AtomicUsize::new(0));
    let (tx, _rx) = crate::backend::events::channel();
    let state = Arc::new(Mutex::new((PathBuf::new(), 0i64)));
    let wedged = Arc::new(Mutex::new(HashMap::new()));
    *state.lock().unwrap() = (PathBuf::from("/dead"), 0);
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let classify: Classify = Arc::new(move |p, _| {
        if p == Path::new("/dead") {
            // Held until the test ends, so its stat cannot run inside the test; bounded so a regression fails instead of hanging.
            let _ = gate
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .recv_timeout(HOLD);
        }
        Some("network")
    });
    let stat: Arc<dyn Fn(&Path) -> i64 + Send + Sync> = Arc::new({
        let seen = Arc::clone(&stat_calls);
        move |_| {
            seen.fetch_add(1, Ordering::Relaxed);
            33
        }
    });
    poll_once(
        Path::new("/dead"),
        &state,
        &wedged,
        &classify,
        &stat,
        MISSES,
        &tx,
    );
    assert!(
        wedged.lock().unwrap().contains_key(&PathBuf::from("/dead")),
        "a blocked classify wedges its own path"
    );
    assert_eq!(stat_calls.load(Ordering::Relaxed), 0, "its stat never runs");
    *state.lock().unwrap() = (PathBuf::from("/live"), 0);
    poll_once(
        Path::new("/live"),
        &state,
        &wedged,
        &classify,
        &stat,
        ANSWERS,
        &tx,
    );
    assert_eq!(
        stat_calls.load(Ordering::Relaxed),
        1,
        "a later folder still stats"
    );
    assert_eq!(state.lock().unwrap().1, 33, "and baselines");
    drop(release);
}

// Closing a watch waits on the kernel, so letting folders go parks their watches for the poll thread.
#[test]
fn letting_go_of_open_folders_closes_no_watch_on_the_callers_thread() {
    let mut state = Watched::default();
    let paths = ["/kept", "/gone"].map(PathBuf::from);
    assert!(state.set_children(paths.iter().cloned().collect()));
    let watches: Vec<_> = (paths.iter())
        .map(|path| {
            let watch = Arc::new(PathWatch::open().expect("this box has no inotify to test with"));
            let weak = Arc::downgrade(&watch);
            state.children[path].locality.lock().unwrap().watch = Some(watch);
            weak
        })
        .collect();
    let alive = || watches.iter().filter(|watch| watch.strong_count() > 0).count();
    assert!(state.set_children(HashSet::from([paths[0].clone()])));
    assert_eq!((state.children.len(), alive()), (1, 2));
    assert!(state.children[&paths[0]].locality.lock().unwrap().watch.is_none());
    drop(std::mem::take(&mut state.retired));
    assert_eq!(alive(), 0);
}
