use super::*;

#[test]
fn fuse_trash_replay_returns_interrupted_nested_delete() {
    let d = TestDir::new("trash-fuse-replay-delete");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let _fuse = recovery::mount_view::Fuse::on();
    let (mut item, _) = fixture(&d, "item", "nested");
    snapshot(&d, &mut item);
    let root = d.join("recovery");
    directory_tests::interrupt_at("a.txt");
    let interrupted = std::panic::catch_unwind(|| {
        item.delete_cancellable(&root, &Cancellation::default(), || {}).unwrap();
    });
    assert!(interrupted.is_err());
    assert!(!item.path.join("sub/a.txt").exists() && !item.info.exists());
    let report = recover(&root).unwrap();
    assert_eq!((report.recovered, report.failures), (1, Vec::new()));
    assert_eq!(std::fs::read_to_string(item.path.join("sub/a.txt")).unwrap(), "payload");
    assert!(item.info.is_file());
}

#[test]
fn fuse_trash_replay_cleans_interrupted_single_and_batched_restores() {
    for batch in [false, true] {
        let d = TestDir::new("trash-fuse-replay-restore");
        let _mode = directory_tests::Mode::start(true, false);
        let _stage = Stage::on();
        let _fuse = recovery::mount_view::Fuse::on();
        let (folder, dest_folder) = fixture(&d, "folder", "nested");
        let root = d.join("recovery");
        INTERRUPT_RESTORE.with(|slot| *slot.borrow_mut() = Some(dest_folder.clone()));
        let interrupted = std::panic::catch_unwind(|| {
            if batch {
                let (file, dest_file) = fixture(&d, "file", "file");
                let _ = restore_many(&[(&file, &dest_file), (&folder, &dest_folder)], &root);
            } else {
                folder.restore(&dest_folder, &root).unwrap();
            }
        });
        assert!(interrupted.is_err());
        assert_eq!(std::fs::read_to_string(dest_folder.join("sub/a.txt")).unwrap(), "payload");
        assert!(INTERRUPT_RESTORE.with(|slot| slot.borrow().is_none()));
        let report = recover(&root).unwrap();
        assert_eq!(report.recovered, if batch { 2 } else { 1 });
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        if batch {
            assert_eq!(std::fs::read_to_string(d.join("original/file")).unwrap(), "payload");
        }
        assert_clean(&d);
    }
}
