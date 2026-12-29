use super::*;

fn refuse_staged_overwrite(op: Op, name: &'static str, skip_reads: usize) {
    let d = TestDir::new("trash-fuse-aliased-stage");
    let _alias = claim_tests::Alias::on();
    let (mut item, original) = fixture(&d, "item", "file");
    let source = if name == "payload" {
        &item.path
    } else {
        &item.info
    };
    let (replacement, bytes) = replace_bytes(&d, source);
    let saved = d.join("saved");
    SWAP.with_borrow_mut(|slot| {
        *slot = Some(Swap {
            name,
            replacement,
            saved: saved.clone(),
            skip_reads,
        });
    });
    let root = d.join("recovery");
    let mut removed = 0;
    let result = if op == Op::Delete {
        snapshot(&d, &mut item);
        item.delete_cancellable(&root, &Cancellation::default(), || removed += 1)
    } else {
        item.restore(&original, &root)
    };
    assert!(SWAP.with_borrow(|slot| slot.is_none()));
    assert!(result.is_err(), "{op:?} accepted the overwritten {name}");
    assert_eq!(removed, 0);
    assert!(!original.exists());
    let source = if name == "payload" {
        &item.path
    } else {
        &item.info
    };
    assert_eq!(std::fs::read(source).unwrap(), bytes);
    assert_ne!(std::fs::read(saved).unwrap(), bytes);
}

#[test]
fn r3_aliased_payload_overwrite_is_refused_during_delete() {
    refuse_staged_overwrite(Op::Delete, "payload", 1);
}

#[test]
fn r3_aliased_payload_overwrite_is_refused_during_restore() {
    refuse_staged_overwrite(Op::Restore, "payload", 0);
}

#[test]
fn r3_aliased_metadata_overwrite_is_refused_during_delete() {
    refuse_staged_overwrite(Op::Delete, "metadata", 0);
}

#[test]
fn r3_aliased_metadata_overwrite_is_refused_during_restore() {
    refuse_staged_overwrite(Op::Restore, "metadata", 1);
}

enum Survivor {
    Exact,
    Alternate,
    AlternateWithStagedChild,
    Replacement,
    ChangedMode,
}

fn replay_surviving_directory(survivor: Survivor, unknown_magic: bool) {
    let d = TestDir::new("trash-fuse-replay-survivor");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let (item, _) = fixture(&d, "item", "nested");
    std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let initial = identity(&item.path).unwrap();
    let mut item =
        Reviewed::inspect(item.path, &format!("l{}:{}", initial.dev, initial.ino)).unwrap();
    snapshot(&d, &mut item);
    let root = d.join("recovery");
    let info = std::fs::read(&item.info).unwrap();
    if matches!(survivor, Survivor::AlternateWithStagedChild) {
        directory_tests::interrupt_at("a.txt");
    }
    let interrupted = std::panic::catch_unwind(|| {
        item.delete_cancellable(&root, &Cancellation::default(), || {
            panic!("interrupted after the first deletion");
        })
        .unwrap();
    });
    assert!(interrupted.is_err());
    assert!(item.path.join("sub").is_dir() && !item.info.exists());
    assert!(!item.path.join("sub/a.txt").exists());
    let quarantine = std::fs::read_dir(d.join("files"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path != &item.path)
        .unwrap();
    let journal = std::fs::read_dir(&root)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let journal_bytes = std::fs::read(&journal).unwrap();
    let survivor_ino = match survivor {
        Survivor::Exact | Survivor::Alternate | Survivor::AlternateWithStagedChild => {
            item.payload.ino
        }
        Survivor::Replacement => {
            std::fs::rename(&item.path, d.join("saved")).unwrap();
            d.dir("files/item/sub");
            std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(0o755)).unwrap();
            let replacement = identity(&item.path).unwrap();
            assert_eq!(
                (replacement.dev, replacement.mode),
                (initial.dev, initial.mode)
            );
            assert_ne!(replacement.ino, initial.ino);
            replacement.ino
        }
        Survivor::ChangedMode => {
            let changed_mode = (initial.mode & 0o777) & !0o077;
            std::fs::set_permissions(&item.path, std::fs::Permissions::from_mode(changed_mode))
                .unwrap();
            item.payload.ino
        }
    };
    if matches!(
        survivor,
        Survivor::Alternate | Survivor::AlternateWithStagedChild
    ) {
        ALTERNATE.set(Some((item.payload.ino, false)));
    }
    let _fuse = (!unknown_magic).then(recovery::mount_view::Fuse::on);
    let _fail_statfs = unknown_magic.then(crate::backend::fsinfo::FailStatfs::on);
    if unknown_magic {
        assert_eq!(crate::backend::fsinfo::magic_of(&d.join("files")), None);
    }
    let report = recover(&root).unwrap();
    assert!(item.path.join("sub").is_dir());
    assert_eq!(item.path.metadata().unwrap().ino(), survivor_ino);
    if matches!(survivor, Survivor::Exact) {
        assert_eq!((report.recovered, report.failures), (1, Vec::new()));
        assert_eq!(std::fs::read(&item.info).unwrap(), info);
        assert!(!quarantine.exists() && !journal.exists());
    } else {
        assert_eq!(
            (report.recovered, report.failures.len()),
            (0, 1),
            "{:?}",
            report.failures
        );
        assert!(!item.info.exists());
        assert_eq!(std::fs::read(quarantine.join("metadata")).unwrap(), info);
        assert_eq!(std::fs::read(journal).unwrap(), journal_bytes);
        if matches!(survivor, Survivor::AlternateWithStagedChild) {
            let child = std::fs::read_dir(&quarantine)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.file_name().unwrap().as_bytes().starts_with(b"entry-"))
                .unwrap();
            assert_eq!(std::fs::read_to_string(child).unwrap(), "payload");
        }
    }
}

#[test]
fn r3_replay_preserves_metadata_when_fuse_directory_inode_alternates() {
    replay_surviving_directory(Survivor::Alternate, false);
}

#[test]
fn r3_replay_preserves_metadata_when_statfs_fails_and_directory_inode_alternates() {
    replay_surviving_directory(Survivor::Alternate, true);
}

#[test]
fn r3_replay_preserves_metadata_with_a_same_mode_replacement_directory() {
    replay_surviving_directory(Survivor::Replacement, false);
}

#[test]
fn r3_replay_rejects_a_surviving_directory_with_changed_mode() {
    replay_surviving_directory(Survivor::ChangedMode, false);
}

#[test]
fn r3_replay_pairs_exact_surviving_directory() {
    replay_surviving_directory(Survivor::Exact, false);
}

#[test]
fn r3_replay_preserves_staged_child_when_its_directory_cannot_be_verified() {
    replay_surviving_directory(Survivor::AlternateWithStagedChild, false);
}

#[test]
fn r3_replay_before_the_first_claim_retires_the_empty_quarantine() {
    let d = TestDir::new("trash-fuse-replay-before-claim");
    let _mode = directory_tests::Mode::start(true, false);
    let _stage = Stage::on();
    let _fuse = recovery::mount_view::Fuse::on();
    let (mut item, _) = fixture(&d, "item", "file");
    snapshot(&d, &mut item);
    let root = d.join("recovery");
    let info = std::fs::read(&item.info).unwrap();
    let interrupted = std::panic::catch_unwind(|| {
        item.claimed(
            Op::Delete,
            &root,
            None,
            || panic!("interrupted before the first claim"),
            |_| panic!("the claim proceeded"),
        )
        .unwrap();
    });
    assert!(interrupted.is_err());
    ALTERNATE.set(Some((item.payload.ino, false)));
    let report = recover(&root).unwrap();
    assert_eq!((report.recovered, report.failures), (1, Vec::new()));
    assert_eq!(std::fs::read(&item.info).unwrap(), info);
    assert_eq!(std::fs::read_to_string(item.path).unwrap(), "payload");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
