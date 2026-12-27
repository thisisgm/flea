// Bounded worker pool for sshfs topdir Trash batches; tracks unfinished moves and publishes late completions.
use super::super::locations;
use super::{
    move_one, transport_message, ItemOutcome, LatePublish, SshfsResult, DRAIN_DEADLINE,
    SSHFS_WORKERS, STALL_DEADLINE,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

static IN_FLIGHT: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub(in crate::backend::topdirtrash) fn is_in_flight(path: &Path) -> bool {
    IN_FLIGHT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(path)
}

pub(in crate::backend::topdirtrash) struct InFlightGuard(PathBuf);

impl InFlightGuard {
    pub(in crate::backend::topdirtrash) fn try_enter(path: &Path) -> Option<Self> {
        let owned = path.to_path_buf();
        IN_FLIGHT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(owned.clone())
            .then(|| Self(owned))
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        IN_FLIGHT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

pub(super) fn run_mount_workers(
    location: locations::Location,
    work: Vec<(usize, PathBuf)>,
    on_late: Option<LatePublish>,
    result: &mut SshfsResult,
) {
    let workers = work.len().min(SSHFS_WORKERS);
    let location = Arc::new(location);
    let refused_parents = Arc::new(Mutex::new(HashSet::new()));
    let mount_refused = Arc::new(AtomicBool::new(false));
    run_workers_with(
        STALL_DEADLINE,
        DRAIN_DEADLINE,
        workers,
        work,
        move |original, stop| move_one(&location, original, &refused_parents, &mount_refused, stop),
        on_late,
        result,
    );
}

fn finish_detached(
    rx: mpsc::Receiver<(usize, ItemOutcome)>,
    handles: Vec<std::thread::JoinHandle<()>>,
    on_late: Option<LatePublish>,
) {
    std::thread::spawn(move || {
        let mut late = Vec::new();
        while let Ok((_, outcome)) = rx.recv() {
            if let ItemOutcome::Moved(entry) = outcome {
                late.push(entry);
            }
        }
        for handle in handles {
            let _ = handle.join();
        }
        if !late.is_empty()
            && let Some(publish) = on_late
        {
            publish(late);
        }
    });
}

fn run_workers_with<F>(
    stall_deadline: Duration,
    drain_deadline: Duration,
    workers: usize,
    work: Vec<(usize, PathBuf)>,
    move_fn: F,
    on_late: Option<LatePublish>,
    result: &mut SshfsResult,
) where
    F: Fn(&Path, &AtomicBool) -> ItemOutcome + Send + Sync + 'static,
{
    let total = work.len();
    let work = Arc::new(work);
    let move_fn = Arc::new(move_fn);
    let next = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let work = Arc::clone(&work);
        let move_fn = Arc::clone(&move_fn);
        let next = Arc::clone(&next);
        let stop = Arc::clone(&stop);
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let pos = next.fetch_add(1, Ordering::Relaxed);
                let Some((idx, original)) = work.get(pos) else {
                    break;
                };
                let outcome = match InFlightGuard::try_enter(original) {
                    Some(_guard) => move_fn(original, &stop),
                    None => ItemOutcome::Cancelled,
                };
                if tx.send((*idx, outcome)).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let mut done = 0usize;
    let mut last_progress = Instant::now();
    let mut transport_err: Option<std::io::Error> = None;
    let mut timed_out = false;
    while done < total {
        let deadline = if transport_err.is_some() {
            drain_deadline
        } else {
            stall_deadline
        };
        let wait = deadline.saturating_sub(last_progress.elapsed());
        if wait.is_zero() {
            stop.store(true, Ordering::Release);
            if transport_err.is_none() {
                timed_out = true;
            }
            break;
        }
        match rx.recv_timeout(wait) {
            Ok((idx, outcome)) => {
                done += 1;
                if transport_err.is_none() {
                    last_progress = Instant::now();
                }
                match outcome {
                    ItemOutcome::Moved(entry) => result.entries.push((idx, entry)),
                    ItemOutcome::Missing => result.missing += 1,
                    ItemOutcome::Fallback => result.fallback.push(idx),
                    ItemOutcome::Cancelled => result.stopped_failed += 1,
                    ItemOutcome::Transport(error) => {
                        stop.store(true, Ordering::Release);
                        if transport_err.is_none() {
                            transport_err = Some(error);
                            last_progress = Instant::now();
                        }
                        result.stopped_failed += 1;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stop.store(true, Ordering::Release);
                if transport_err.is_none() {
                    timed_out = true;
                }
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if timed_out {
        result.stopped_failed += total.saturating_sub(done);
        result.stop_reason.get_or_insert_with(|| {
            "The Trash took too long to answer; whether the remaining items moved is unknown"
                .to_string()
        });
        finish_detached(rx, handles, on_late);
        return;
    }
    if let Some(error) = transport_err {
        let unconfirmed = total.saturating_sub(done);
        result.stopped_failed += unconfirmed;
        result
            .stop_reason
            .get_or_insert_with(|| transport_message(&error, true));
        finish_detached(rx, handles, on_late);
        return;
    }
    for handle in handles {
        let _ = handle.join();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{prepare_mount, run_bounded};
    use super::*;
    use crate::backend::testdir::TestDir;
    use crate::backend::trash::Entry;

    #[test]
    fn answers_extend_the_setup_and_silence_ends_it() {
        let d = TestDir::new("sshfs-setup-progress");
        let top = d.dir("mnt").canonicalize().unwrap();
        let sub = d.dir("mnt/sub").canonicalize().unwrap();
        let replies = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&replies);
        // Ten replies take longer than the bound, and one may come 400 ms late on a busy machine.
        let setup = run_bounded(Duration::from_millis(500), move |answered| {
            let hooked = || {
                seen.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(60));
                answered();
            };
            prepare_mount(top, vec![sub], None, &hooked)
        });
        assert!(setup.is_some_and(|s| s.location.is_some()), "healthy slow setup succeeds past silence bound");
        assert!(replies.load(Ordering::Relaxed) >= 10, "at_checked reported every open, stat, and mkdir reply");

        let (_hold, never) = mpsc::channel::<()>();
        let silent = run_bounded(Duration::from_millis(50), move |answered| {
            answered();
            let _ = never.recv();
        });
        assert_eq!(silent, None);
    }

    #[test]
    fn transport_error_returns_after_drain_without_joining_blocked_worker() {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (started_rx, started_tx) = (Arc::new(Mutex::new(started_rx)), Arc::new(Mutex::new(started_tx)));
        let work: Vec<(usize, PathBuf)> = (0..4).map(|i| (i, PathBuf::from(format!("/sshfs/item-{i}")))).collect();
        let mut result = SshfsResult { entries: Vec::new(), missing: 0, fallback: Vec::new(), stopped_failed: 0, stop_reason: None };
        let started = Instant::now();
        run_workers_with(
            Duration::from_secs(5),
            Duration::from_millis(80),
            2,
            work,
            move |path, _| {
                if path.ends_with("item-0") {
                    let _ = started_rx.lock().unwrap().recv_timeout(Duration::from_millis(500));
                    return ItemOutcome::Transport(std::io::Error::from_raw_os_error(104));
                }
                let _ = started_tx.lock().unwrap().send(());
                let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(3));
                ItemOutcome::Fallback
            },
            None,
            &mut result,
        );
        let elapsed = started.elapsed();
        drop(release_tx);
        assert!(elapsed < Duration::from_secs(1), "must not hang on blocked worker (took {elapsed:?})");
        assert_eq!(result.stopped_failed, 4);
        assert!(result.stop_reason.as_deref().is_some_and(|m| m.contains("whether the remaining items moved is unknown")));
    }

    #[test]
    fn blocked_worker_released_after_timeout_tracks_in_flight_and_publishes_late_move() {
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (late_tx, late_rx) = mpsc::channel::<Vec<Entry>>();
        let entered_tx = Arc::new(Mutex::new(entered_tx));
        let release_rx = Arc::new(Mutex::new(release_rx));
        let target = PathBuf::from("/sshfs/late-in-flight-item");
        let work = vec![(0, target.clone())];
        let mut result = SshfsResult { entries: Vec::new(), missing: 0, fallback: Vec::new(), stopped_failed: 0, stop_reason: None };
        let saw_stop = Arc::new(AtomicBool::new(false));
        let saw_stop_w = Arc::clone(&saw_stop);
        run_workers_with(
            Duration::from_millis(60),
            Duration::from_millis(40),
            1,
            work,
            move |path, stop| {
                let _ = entered_tx.lock().unwrap().send(());
                let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
                saw_stop_w.store(stop.load(Ordering::Acquire), Ordering::Release);
                ItemOutcome::Moved(Entry { original: path.to_path_buf(), uri: "trash:///.flea-topdir/late".into(), before: Vec::new(), trashed_at: String::new(), folder: None })
            },
            Some(Arc::new(move |entries| { let _ = late_tx.send(entries); })),
            &mut result,
        );
        let _ = entered_rx.recv_timeout(Duration::from_secs(1));
        assert_eq!(result.stopped_failed, 1);
        assert!(is_in_flight(&target), "unfinished move stays tracked while worker is blocked");
        let _ = release_tx.send(());
        let published = late_rx.recv_timeout(Duration::from_secs(2)).expect("late completion published");
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].original, target);
        assert!(saw_stop.load(Ordering::Acquire), "worker saw stop flag before finishing");
        assert!(!is_in_flight(&target), "in-flight tracker cleared after worker finished");
    }

    #[test]
    fn move_one_checks_stop_between_reserve_and_rename_and_cleans_trashinfo() {
        let d = TestDir::new("sshfs-move-cancelled");
        let top = d.dir("mnt").canonicalize().unwrap();
        let file = d.file("mnt/keep.txt", "still here");
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        let refused = Mutex::new(HashSet::new());
        let stop = Arc::new(AtomicBool::new(false));
        let trip = Arc::clone(&stop);
        let info_dir = locations::fd_path(&loc.info);
        super::super::test_before_rename(&file, move || {
            assert_eq!(std::fs::read_dir(&info_dir).unwrap().count(), 1, "reserve created .trashinfo");
            trip.store(true, Ordering::Release);
        });
        let mount_refused = AtomicBool::new(false);
        let outcome = move_one(&loc, &file, &refused, &mount_refused, &stop);
        assert!(matches!(outcome, ItemOutcome::Cancelled));
        assert!(file.exists(), "cancelled move left file intact without rename");
        assert_eq!(std::fs::read_dir(locations::fd_path(&loc.files)).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(locations::fd_path(&loc.info)).unwrap().count(), 0, "reserved .trashinfo cleaned up");
    }

    #[test]
    fn a_record_the_server_refuses_to_keep_leaves_the_item_in_place() {
        const ENOSPC: i32 = 28;
        const EDQUOT: i32 = 122;
        let d = TestDir::new("sshfs-record-refused");
        let top = d.dir("mnt").canonicalize().unwrap();
        let file = d.file("mnt/keep.txt", "still here");
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        let count = |dir: &std::fs::File| std::fs::read_dir(locations::fd_path(dir)).unwrap().count();
        let go = || move_one(&loc, &file, &Mutex::new(HashSet::new()), &AtomicBool::new(false), &AtomicBool::new(false));
        for code in [ENOSPC, EDQUOT] {
            crate::backend::hometrash::test_fail_record_sync(code);
            assert!(matches!(go(), ItemOutcome::Fallback), "{code} leaves the answer to gio");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "still here");
            assert_eq!((count(&loc.files), count(&loc.info)), (0, 0), "no record and no payload in the Trash");
        }
        let _ = crate::backend::hometrash::test_take_record_syncs();
        assert!(matches!(go(), ItemOutcome::Moved(_)));
        assert_eq!(crate::backend::hometrash::test_take_record_syncs(), 1, "the record is flushed before the move");
        assert_eq!((count(&loc.files), count(&loc.info)), (1, 1));
    }

    #[test]
    fn move_one_read_only_folder_leaves_no_orphan_hardlink_when_renameat2_unsupported() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let d = TestDir::new("sshfs-move-one-ro");
        let top = d.dir("mnt").canonicalize().unwrap();
        let locked = d.dir("mnt/locked");
        let file = d.file("mnt/locked/owned.txt", "keep");
        let loc = locations::at(&top, true).into_iter().next().unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        struct Unlock(PathBuf);
        impl Drop for Unlock {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
                crate::backend::renamecompat::test_force_fallback(false);
            }
        }
        let _unlock = Unlock(locked);
        let refused = Mutex::new(HashSet::new());
        let stop = AtomicBool::new(false);
        crate::backend::renamecompat::test_force_fallback(true);
        let mount_refused = AtomicBool::new(false);
        let outcome = move_one(&loc, &file, &refused, &mount_refused, &stop);
        assert!(matches!(outcome, ItemOutcome::Fallback));
        assert_eq!(std::fs::read_dir(locations::fd_path(&loc.files)).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(locations::fd_path(&loc.info)).unwrap().count(), 0);
        assert_eq!(file.symlink_metadata().unwrap().nlink(), 1);
    }
}
