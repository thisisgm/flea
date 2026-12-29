use super::*;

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

fn only_entry(folder: &Path, skip: &Path) -> PathBuf {
    let mut entries = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path != skip);
    let found = entries.next().unwrap();
    assert!(entries.next().is_none());
    found
}

// Another process moves the folder aside and puts its own at the name, before or after the first removal.
fn replaced_folder_never_gets_the_metadata(removals: usize) {
    let d = TestDir::new("trash-fuse-r2-root-swap");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    snapshot(&d, &mut item);
    let info = std::fs::read(&item.info).unwrap();
    let saved = d.join("saved");
    let replacement = d.dir("replacement");
    let arrived = identity(&replacement).unwrap();
    assert_eq!((arrived.dev, arrived.mode), (item.payload.dev, item.payload.mode));
    let root = d.join("recovery");
    let swap = || {
        std::fs::rename(&item.path, &saved).unwrap();
        std::fs::rename(&replacement, &item.path).unwrap();
    };
    let mut removed = 0;
    let refused = item
        .claimed(Op::Delete, &root, None, || {}, |claimed| {
            if removals == 0 {
                swap();
            }
            item.delete_claimed(claimed, &Cancellation::default(), &mut || {
                removed += 1;
                if removed == removals {
                    swap();
                }
            })
        })
        .unwrap_err();
    assert_eq!(removed, removals);
    assert!(!item.info.exists(), "the replacement folder got the metadata");
    let quarantine = only_entry(&d.join("files"), &item.path);
    assert_eq!(refused.outcome(), &Outcome::Stuck(Op::Delete, quarantine.clone()));
    assert_eq!(std::fs::read(quarantine.join("metadata")).unwrap(), info);
    let journal = only_entry(&root, Path::new(""));
    assert_eq!(identity(&item.path).unwrap().ino, arrived.ino);
    assert_eq!(saved.join("sub/a.txt").exists(), removals == 0);
    // Recovery refuses the replacement too, and pairs the metadata once the reviewed folder is back.
    let _fuse = recovery::mount_view::Fuse::on();
    let report = recover(&root).unwrap();
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert!(!item.info.exists() && quarantine.join("metadata").exists() && journal.exists());
    std::fs::rename(&item.path, &replacement).unwrap();
    std::fs::rename(&saved, &item.path).unwrap();
    let report = recover(&root).unwrap();
    assert_eq!((report.recovered, report.failures), (1, Vec::new()));
    assert_eq!(std::fs::read(&item.info).unwrap(), info);
    assert!(!quarantine.exists() && !journal.exists());
}

#[test]
fn r2_replacement_folder_before_the_first_removal_never_gets_the_metadata() {
    replaced_folder_never_gets_the_metadata(0);
}

#[test]
fn r2_replacement_folder_after_the_first_removal_never_gets_the_metadata() {
    replaced_folder_never_gets_the_metadata(1);
}

#[test]
fn r2_child_change_before_first_removal_returns_the_metadata_and_is_not_partial() {
    let d = TestDir::new("trash-fuse-r2-child-change");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    snapshot(&d, &mut item);
    let info = std::fs::read(&item.info).unwrap();
    let root = d.join("recovery");
    let refused = item
        .claimed(Op::Delete, &root, None, || {}, |claimed| {
            std::fs::write(item.path.join("sub/a.txt"), "changed after review").unwrap();
            item.delete_claimed(claimed, &Cancellation::default(), &mut || {
                panic!("removed an unverified item");
            })
        })
        .unwrap_err();
    assert_eq!(refused.outcome(), &Outcome::ItemChanged);
    assert_eq!(std::fs::read(&item.info).unwrap(), info);
    assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn r2_staged_file_that_cannot_return_keeps_its_metadata_beside_it() {
    let d = TestDir::new("trash-fuse-r2-staged-collision");
    let (mut item, _) = fixture(&d, "item", "file");
    snapshot(&d, &mut item);
    let info = std::fs::read(&item.info).unwrap();
    let root = d.join("recovery");
    let refused = item
        .claimed(Op::Delete, &root, None, || {}, |_| {
            std::fs::write(&item.path, "arrival").unwrap();
            Err(Refusal::changed("refused after the claim"))
        })
        .unwrap_err();
    let quarantine = only_entry(&d.join("files"), &item.path);
    assert_eq!(refused.outcome(), &Outcome::Stuck(Op::Delete, quarantine.clone()));
    assert_eq!(std::fs::read_to_string(&item.path).unwrap(), "arrival");
    assert!(!item.info.exists(), "the arrival got the metadata");
    assert_eq!(std::fs::read(quarantine.join("metadata")).unwrap(), info);
    std::fs::rename(&item.path, d.join("arrival")).unwrap();
    let report = recover(&root).unwrap();
    assert_eq!((report.recovered, report.failures), (1, Vec::new()));
    assert_eq!(std::fs::read_to_string(&item.path).unwrap(), "payload");
    assert_eq!(std::fs::read(&item.info).unwrap(), info);
}
