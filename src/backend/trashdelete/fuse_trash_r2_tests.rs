use super::*;

#[test]
fn r2_replay_pairs_surviving_directory_with_alternate_inode() {
    for changed_mode in [false, true] {
        let d = TestDir::new("trash-fuse-r2-replay");
        let _mode = directory_tests::Mode::start(true, false);
        let _stage = Stage::on();
        let _fuse = recovery::mount_view::Fuse::on();
        let (mut item, _) = fixture(&d, "item", "nested");
        snapshot(&d, &mut item);
        let root = d.join("recovery");
        let info = std::fs::read(&item.info).unwrap();
        let interrupted = std::panic::catch_unwind(|| {
            item.delete_cancellable(&root, &Cancellation::default(), || {
                panic!("interrupted after the first deletion");
            })
            .unwrap();
        });
        assert!(interrupted.is_err());
        assert!(item.path.join("sub").is_dir() && !item.info.exists());
        assert!(!item.path.join("sub/a.txt").exists());
        if changed_mode {
            std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        ALTERNATE.set(Some((item.payload.ino, changed_mode)));
        let report = recover(&root).unwrap();
        assert!(item.path.join("sub").is_dir());
        if changed_mode {
            assert_eq!(report.recovered, 0);
            assert_eq!(report.failures.len(), 1);
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
            let quarantine = std::fs::read_dir(d.join("files"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path != &item.path)
                .unwrap();
            assert_eq!(std::fs::read(quarantine.join("metadata")).unwrap(), info);
        } else {
            assert_eq!((report.recovered, report.failures), (1, Vec::new()));
            assert_eq!(std::fs::read(&item.info).unwrap(), info);
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        }
    }
}

#[test]
fn r2_locked_alternating_fuse_folder_can_be_emptied_and_gives_back_its_mode() {
    // SAFETY: geteuid takes no arguments and cannot fail.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    for cancel in [false, true] {
        let d = TestDir::new("trash-fuse-r2-locked");
        let _mode = directory_tests::Mode::start(true, false);
        let _stage = Stage::on();
        let (mut item, _) = fixture(&d, "item", "nested");
        let sub = File::open(item.path.join("sub")).unwrap();
        sub.set_permissions(std::fs::Permissions::from_mode(0o555))
            .unwrap();
        snapshot(&d, &mut item);
        ALTERNATE.set(Some((sub.metadata().unwrap().ino(), true)));
        let flag = Arc::new(AtomicBool::new(false));
        let mut removed = 0;
        let result = item.delete_cancellable(
            &d.join("recovery"),
            &Cancellation::operation(flag.clone()),
            || {
                removed += 1;
                flag.store(cancel, Ordering::Relaxed);
            },
        );
        let mode = sub.metadata().unwrap().mode() & 0o777;
        sub.set_permissions(std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert_eq!(mode, 0o555);
        if cancel {
            assert!(result.is_err());
            assert_eq!(removed, 1);
            assert!(item.path.join("sub").is_dir() && item.info.is_file());
            assert!(!item.path.join("sub/a.txt").exists());
            assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
        } else {
            result.unwrap();
            assert_eq!(removed, 3);
            assert_clean(&d);
        }
    }
}

#[test]
fn r2_stable_fuse_unreadable_file_can_be_deleted_and_restored() {
    for restore in [false, true] {
        let d = TestDir::new("trash-fuse-r2-unreadable");
        let _mode = directory_tests::Mode::start(true, false);
        let (item, original) = fixture(&d, "item", "file");
        let mut item = write_only(item);
        if File::open(&item.path).is_ok() {
            return;
        }
        let root = d.join("recovery");
        if restore {
            item.restore(&original, &root).unwrap();
            assert_eq!(original.metadata().unwrap().mode() & 0o777, 0o200);
            std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(std::fs::read_to_string(&original).unwrap(), "payload");
        } else {
            snapshot(&d, &mut item);
            let mut removed = 0;
            item.delete_cancellable(&root, &Cancellation::default(), || removed += 1)
                .unwrap();
            assert_eq!(removed, 1);
        }
        assert_clean(&d);
    }
}

fn write_only(item: Reviewed) -> Reviewed {
    std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(0o200)).unwrap();
    let metadata = item.path.symlink_metadata().unwrap();
    Reviewed::inspect(
        item.path,
        &format!("l{}:{}", metadata.dev(), metadata.ino()),
    )
    .unwrap()
}

#[test]
fn r2_renumbered_unreadable_fuse_file_reports_the_watch_error() {
    let d = TestDir::new("trash-fuse-r2-watch-error");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (item, original) = fixture(&d, "item", "file");
    let item = write_only(item);
    if File::open(&item.path).is_ok() {
        return;
    }
    let root = d.join("recovery");
    let error = item.restore(&original, &root).unwrap_err();
    assert_ne!(error.outcome(), &Outcome::ConfirmAgain);
    assert!(error.detail().contains("os error 13"), "{error:?}");
    assert!(item.path.is_file() && item.info.is_file() && !original.exists());
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn r2_fuse_folder_swap_before_first_removal_is_not_partial() {
    let d = TestDir::new("trash-fuse-r2-before-first");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    snapshot(&d, &mut item);
    let saved = d.join("saved");
    let replacement = d.dir("replacement");
    let root = d.join("recovery");
    let refused = item
        .claimed(
            Op::Delete,
            &root,
            None,
            || {},
            |claimed| {
                std::fs::rename(&item.path, &saved).unwrap();
                std::fs::rename(&replacement, &item.path).unwrap();
                item.delete_claimed(claimed, &Cancellation::default(), &mut || {
                    panic!("removed an unverified item");
                })
            },
        )
        .unwrap_err();
    assert_eq!(refused.outcome(), &Outcome::ItemChanged);
    assert!(saved.join("sub/a.txt").is_file() && item.path.is_dir() && item.info.is_file());
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}
