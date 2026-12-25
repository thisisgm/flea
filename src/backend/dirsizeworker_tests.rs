use super::*;
// Depth 1900 exceeds the 1024 open-file limit of a per-level-descriptor traversal like remove_dir_all, so cleanup runs on every exit including panic while the walk itself holds one listing (see dirsize.rs).
const DEEP_DEPTH: usize = 1900;

struct DeepTree {
    sandbox: super::super::testdir::TestDir,
    leaf: PathBuf,
}

impl DeepTree {
    // Depth stays what the stack proof was taken at: under PATH_MAX as paths, over any real tree.
    fn build(tag: &str) -> Self {
        let sandbox = super::super::testdir::TestDir::new(tag);
        let mut leaf = sandbox.path().to_path_buf();
        for _ in 0..DEEP_DEPTH {
            leaf.push("d");
            sandbox.assert_contains(&leaf);
            std::fs::create_dir(&leaf).unwrap();
        }
        Self { sandbox, leaf }
    }
    fn root(&self) -> &std::path::Path {
        self.sandbox.path()
    }
}

impl Drop for DeepTree {
    fn drop(&mut self) {
        // Bottom up, one rmdir at a time; whatever this cannot take falls through to the sandbox drop.
        while self.leaf != self.sandbox.path() {
            if std::fs::remove_dir(&self.leaf).is_err() {
                break;
            }
            self.leaf.pop();
        }
    }
}

// A test dying before manual cleanup leaves its tree to the sandbox drop, whose remove_dir_all holds a descriptor per level.
#[test]
fn a_deep_tree_is_removed_even_when_its_test_fails_before_cleanup() {
    let slot: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    // No invariant crosses the panic: the slot write completes before it.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let tree = DeepTree::build("size-deep-unwind");
        *slot.lock().unwrap() = Some(tree.root().to_path_buf());
        panic!("simulated failure before cleanup");
    }));
    assert!(result.is_err(), "the simulated failure did not panic");
    let kept = slot.lock().unwrap().take().unwrap();
    assert!(
        !kept.exists(),
        "a failed deep test left its tree behind: {}",
        kept.display()
    );
}

#[test]
fn deep_directory_tree_fits_the_worker_stack() {
    let tree = DeepTree::build("size-deep");
    let (events, rx) = crate::backend::events::channel();
    let mut worker = Worker::new(events);
    worker.start(vec![(0, tree.root().to_path_buf())]);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(10)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&done));
    assert!(done.result.bytes > 0);
    assert!(
        !done.result.partial,
        "the walk reached the bottom of the tree rather than stopping short of it"
    );
}

#[test]
fn cancelled_running_job_cannot_publish_to_reused_row() {
    let (events, rx) = crate::backend::events::channel();
    let (entered, entry) = channel();
    let (release, released) = channel();
    let mut worker = Worker::with_walk(events, move |_, cancelled| {
        entered.send(()).unwrap();
        released.recv().unwrap();
        dirsize::DirSize {
            bytes: 42,
            partial: cancelled(),
        }
    });
    worker.start(vec![(0, PathBuf::new())]);
    entry.recv_timeout(Duration::from_secs(2)).unwrap();
    worker.cancel();
    assert!(worker.busy());
    assert!(!worker.contains(0, DirSizeMode::Size));
    release.send(()).unwrap();
    let Event::DirSize(old) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(old.result.partial);
    assert!(!worker.accept(&old));
    assert!(!worker.busy());
    worker.start(vec![(0, PathBuf::new())]);
    entry.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(!worker.accept(&old));
    assert!(worker.busy());
    release.send(()).unwrap();
    let Event::DirSize(new) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(!new.result.partial);
    assert!(worker.accept(&new));
    assert!(!worker.busy());
}

#[test]
fn a_completed_row_does_not_release_later_rows_in_same_batch() {
    let (events, rx) = crate::backend::events::channel();
    let (release, released) = channel();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut worker = Worker::with_walk(events, move |_, _| {
        if seen.fetch_add(1, Ordering::Relaxed) == 1 {
            released.recv().unwrap();
        }
        dirsize::DirSize {
            bytes: 7,
            partial: false,
        }
    });
    worker.start(vec![
        (0, PathBuf::from("first")),
        (1, PathBuf::from("second")),
    ]);
    let Event::DirSize(first) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&first));
    assert!(worker.busy());
    release.send(()).unwrap();
    let Event::DirSize(second) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&second));
    assert!(!worker.busy());
}

#[test]
fn cancellation_skips_queued_paths_and_fresh_batch_progresses() {
    let (events, rx) = crate::backend::events::channel();
    let (entered, entry) = channel();
    let (release, released) = channel();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut worker = Worker::with_walk(events, move |_, cancelled| {
        let call = seen.fetch_add(1, Ordering::Relaxed);
        if call == 0 {
            entered.send(()).unwrap();
            released.recv().unwrap();
        }
        dirsize::DirSize {
            bytes: 9,
            partial: cancelled(),
        }
    });
    worker.start(vec![
        (0, PathBuf::from("running")),
        (1, PathBuf::from("skipped")),
    ]);
    entry.recv_timeout(Duration::from_secs(2)).unwrap();
    worker.cancel();
    release.send(()).unwrap();
    for _ in 0..2 {
        let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!()
        };
        assert!(!worker.accept(&done));
    }
    assert!(!worker.busy());
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    worker.start(vec![(2, PathBuf::from("fresh"))]);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&done));
    assert!(!worker.busy());
}

#[test]
fn duplicate_done_cannot_release_or_reuse_a_batch_slot() {
    let (events, rx) = crate::backend::events::channel();
    let (entered, entry) = channel();
    let (release, released) = channel();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut worker = Worker::with_walk(events, move |_, _| {
        if seen.fetch_add(1, Ordering::Relaxed) == 1 {
            entered.send(()).unwrap();
            released.recv().unwrap();
        }
        dirsize::DirSize {
            bytes: 11,
            partial: false,
        }
    });
    worker.start(vec![(0, PathBuf::from("old"))]);
    let Event::DirSize(old) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&old));
    worker.start(vec![(0, PathBuf::from("new"))]);
    entry.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(!worker.accept(&old));
    assert!(worker.busy());
    release.send(()).unwrap();
    let Event::DirSize(new) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&new));
    assert!(!worker.busy());
}

#[test]
fn duplicate_rows_are_walked_once_and_all_unique_rows_release_batch() {
    let (events, rx) = crate::backend::events::channel();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut worker = Worker::with_walk(events, move |_, _| {
        seen.fetch_add(1, Ordering::Relaxed);
        dirsize::DirSize {
            bytes: 13,
            partial: false,
        }
    });
    worker.start(vec![
        (0, PathBuf::from("first")),
        (0, PathBuf::from("duplicate")),
        (1, PathBuf::from("second")),
        (1, PathBuf::from("duplicate")),
    ]);
    for _ in 0..2 {
        let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!()
        };
        assert!(worker.accept(&done));
    }
    assert!(rx.try_recv().is_err());
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert!(!worker.busy());
}

#[test]
fn issue_533_worker_dedup_is_mode_aware_so_opposite_mode_is_not_dropped() {
    use crate::backend::proto::dircount::DirSizeMode;
    use crate::backend::testdir::TestDir;

    let dir = TestDir::new("worker-mode-dedup");
    let sub = dir.dir("sub");
    dir.file("sub/file.txt", "hello");

    let (events, rx) = crate::backend::events::channel();
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let mut worker = Worker::with_walk(events, move |_, _| {
        let _ = entered_tx.send(());
        let _ = release_rx.recv();
        dirsize::DirSize {
            bytes: 99,
            partial: false,
        }
    });
    worker.submit_mode(vec![(0, sub.clone())], DirSizeMode::Size);
    entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(worker.contains(0, DirSizeMode::Size));
    assert!(!worker.contains(0, DirSizeMode::Items { hidden: false }));

    // Submitting Items mode for the same row while Size is in-flight must not be dropped.
    worker.submit_mode(vec![(0, sub)], DirSizeMode::Items { hidden: false });
    assert!(worker.contains(0, DirSizeMode::Items { hidden: false }));
    release_tx.send(()).unwrap();

    let mut modes = Vec::new();
    for _ in 0..2 {
        let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!()
        };
        assert!(worker.accept(&done));
        modes.push((done.mode, done.result.bytes));
    }
    assert!(modes.contains(&(DirSizeMode::Size, 99)));
    assert!(modes.contains(&(DirSizeMode::Items { hidden: false }, 1)));
    assert!(!worker.busy());
}

#[test]
fn issue_533_items_mode_arms_no_watches_and_preserves_incremental_size_refresh() {
    use crate::backend::dirsizewatch::Settled;
    use crate::backend::proto::dircount::DirSizeMode;
    use crate::backend::testdir::TestDir;

    let dir = TestDir::new("worker-items-vs-incremental-size");
    let sub = dir.dir("sub");
    dir.dir("sub/nested");
    dir.file("sub/nested/a.txt", "hello");
    dir.file("sub/.hidden", "dot");

    let (events, rx) = crate::backend::events::channel();
    let mut worker = Worker::new(events);

    // Items mode counts 1st-level children and arms zero dirsize watches.
    worker.submit_mode(vec![(0, sub.clone())], DirSizeMode::Items { hidden: false });
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&done));
    assert_eq!(done.mode, DirSizeMode::Items { hidden: false });
    assert_eq!((done.result.bytes, done.result.partial), (1, false));
    assert!(!done.pins.fresh());
    assert_eq!(worker.watch.held(), 0);

    // Size mode walks, arms watches, and settles for incremental #868 refresh.
    worker.submit_mode(vec![(0, sub.clone())], DirSizeMode::Size);
    let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&done));
    assert_eq!(done.mode, DirSizeMode::Size);
    assert!(done.pins.fresh());
    assert!(worker.watch.held() > 0);
    let first_bytes = done.result.bytes;
    let mut settled = Settled::default();
    assert!(settled.settle(sub.clone(), first_bytes, done.pins));

    // Mutate nested content, wait for inotify, then refresh incrementally via submit_seeded.
    dir.file("sub/nested/b.txt", "world-extra-bytes");
    let wait_end = Instant::now() + Duration::from_secs(5);
    while settled.get(&sub).is_some() {
        assert!(Instant::now() < wait_end, "watch never saw nested write");
        std::thread::sleep(Duration::from_millis(5));
    }
    let seed = settled.take_dirty(&sub).expect("dirty pins retained");
    worker.submit_seeded(vec![(0, sub.clone(), Some(seed))], DirSizeMode::Size);
    let Event::DirSize(refreshed) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&refreshed));
    assert_eq!(refreshed.mode, DirSizeMode::Size);
    assert!(refreshed.result.bytes > first_bytes);
    assert!(!refreshed.result.partial);
    assert!(refreshed.pins.fresh());

    // Passing a seed to Items mode still strips watches and answers 1st-level count.
    worker.submit_seeded(
        vec![(0, sub, Some(refreshed.pins))],
        DirSizeMode::Items { hidden: true },
    );
    let Event::DirSize(items) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!()
    };
    assert!(worker.accept(&items));
    assert_eq!(items.mode, DirSizeMode::Items { hidden: true });
    assert_eq!((items.result.bytes, items.result.partial), (2, false));
    assert!(!items.pins.fresh());
    assert_eq!(worker.watch.held(), 0);
}
