use super::*;
use crate::backend::testdir::TestDir;
use recovery::batch::{
    BTRFS_SYNCFS_MIN, FSYNC_CALLS, FSYNC_DIRS, NO_SYNCFS, PROBE, SYNCFS_CALLS, TEST_FS_MAGIC,
};
use std::collections::BTreeSet;

const EXT4_MAGIC: i64 = 0xEF53;
const BTRFS_MAGIC: i64 = 0x9123683E;
const XFS_MAGIC: i64 = 0x58465342;

fn fixture_in(d: &TestDir, targets: &[PathBuf]) -> Vec<(Reviewed, PathBuf)> {
    d.dir("files");
    d.dir("info");
    d.dir("recovery");
    targets
        .iter()
        .enumerate()
        .map(|(index, original)| {
            d.file(
                &format!("info/item{index}.trashinfo"),
                &format!("[Trash Info]\nPath={}\n", original.display()),
            );
            let path = d.file(&format!("files/item{index}"), &format!("payload{index}"));
            let metadata = path.symlink_metadata().unwrap();
            let reviewed =
                Reviewed::inspect(path, &format!("l{}:{}", metadata.dev(), metadata.ino()))
                    .unwrap();
            (reviewed, original.clone())
        })
        .collect()
}

fn reset_sync_probes() {
    PROBE.with(|probe| probe.borrow_mut().clear());
    SYNCFS_CALLS.with(|count| count.set(0));
    FSYNC_CALLS.with(|count| count.set(0));
    FSYNC_DIRS.with(|dirs| dirs.borrow_mut().clear());
    recovery::ITEM_BARRIERS.with(|count| count.set(0));
    let _ = FolderSyncs::take_synced();
}

fn restore_all(d: &TestDir, items: &[(Reviewed, PathBuf)]) -> Vec<Result<(), Refusal>> {
    let folders = FolderSyncs::open();
    let requests: Vec<_> = items
        .iter()
        .map(|(item, original)| (item, original.as_path()))
        .collect();
    let results = restore_many(&requests, &d.join("recovery"));
    for ((_, original), result) in items.iter().zip(&results) {
        if result.is_ok()
            && let Some(parent) = original.parent()
        {
            FolderSyncs::restored(parent);
        }
    }
    drop(folders);
    results
}

fn synced_dirs_in(phase: &str) -> BTreeSet<PathBuf> {
    FSYNC_DIRS.with(|dirs| {
        dirs.borrow()
            .iter()
            .filter(|(p, _)| p == phase)
            .map(|(_, path)| path.clone())
            .collect()
    })
}

struct SyncPolicyGuard;
impl SyncPolicyGuard {
    fn no_syncfs() -> Self {
        NO_SYNCFS.with(|flag| flag.set(true));
        Self
    }
    fn magic(magic: i64) -> Self {
        TEST_FS_MAGIC.with(|slot| slot.set(Some(magic)));
        Self
    }
}
impl Drop for SyncPolicyGuard {
    fn drop(&mut self) {
        NO_SYNCFS.with(|flag| flag.set(false));
        TEST_FS_MAGIC.with(|slot| slot.set(None));
    }
}

#[test]
fn restore_five_files_avoids_syncfs_and_syncs_each_touched_folder() {
    let d = TestDir::new("restore-small-no-syncfs");
    let back_a = d.dir("back_a");
    let back_b = d.dir("back_b");
    let targets = vec![
        back_a.join("item0"),
        back_b.join("item1"),
        back_a.join("item2"),
        back_b.join("item3"),
        back_a.join("item4"),
    ];
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();

    let results = restore_all(&d, &items);
    assert!(results.iter().all(Result::is_ok));
    assert_eq!(
        SYNCFS_CALLS.with(|c| c.get()),
        0,
        "restoring 5 files must not call syncfs"
    );
    assert_eq!(recovery::ITEM_BARRIERS.with(|c| c.get()), 0);
    assert_eq!(
        PROBE.with(|p| p.borrow().clone()),
        [
            "preparation",
            "completed moves",
            "empty quarantines",
            "completion markers"
        ]
    );
    assert!(FSYNC_CALLS.with(|count| count.get()) >= 20);

    let files = std::fs::canonicalize(d.join("files")).unwrap();
    let info = std::fs::canonicalize(d.join("info")).unwrap();
    let recovery_dir = std::fs::canonicalize(d.join("recovery")).unwrap();
    let canon_a = std::fs::canonicalize(&back_a).unwrap();
    let canon_b = std::fs::canonicalize(&back_b).unwrap();

    let prep_dirs = synced_dirs_in("preparation");
    assert!(prep_dirs.contains(&recovery_dir) && prep_dirs.contains(&files));

    let moved_dirs = synced_dirs_in("completed moves");
    for dir in [&canon_a, &canon_b, &files, &info] {
        assert!(
            moved_dirs.contains(dir),
            "missing completed-moves fsync for {}",
            dir.display()
        );
    }
    assert_eq!(synced_dirs_in("empty quarantines").len(), 5);

    let closed: BTreeSet<_> = FolderSyncs::take_synced().into_iter().collect();
    for dir in [&back_a, &back_b, &files, &d.join("recovery")] {
        assert!(closed.contains(dir));
    }
    for (index, (_, original)) in items.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(original).unwrap(),
            format!("payload{index}")
        );
    }
    assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(d.join("info")).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

#[test]
fn restore_small_batch_syncs_recreated_missing_parents_before_metadata_removal() {
    let d = TestDir::new("restore-small-missing-parents");
    let base = d.dir("back");
    let targets = vec![
        base.join("new_a/deep/item0"),
        base.join("new_a/deep/item1"),
        base.join("new_b/item2"),
    ];
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();

    assert!(restore_all(&d, &items).iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);
    let moved_dirs = synced_dirs_in("completed moves");
    for expected in [
        base.clone(),
        base.join("new_a"),
        base.join("new_a/deep"),
        base.join("new_b"),
        d.join("files"),
        d.join("info"),
    ] {
        let canon = std::fs::canonicalize(&expected).unwrap();
        assert!(
            moved_dirs.contains(&canon),
            "missing fsync for {}",
            canon.display()
        );
    }
}

#[test]
fn restore_small_batch_syncs_rollback_folders_on_partial_failure() {
    let d = TestDir::new("restore-small-partial");
    let back = d.dir("back");
    let targets: Vec<_> = (0..4).map(|i| back.join(format!("item{i}"))).collect();
    let items = fixture_in(&d, &targets);
    d.file("back/item1", "keep collision");
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();

    let results = restore_all(&d, &items);
    assert!(results[0].is_ok() && results[1].is_err() && results[2].is_ok() && results[3].is_ok());
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);
    let moved_dirs = synced_dirs_in("completed moves");
    assert!(moved_dirs.contains(&std::fs::canonicalize(&back).unwrap()));
    assert!(moved_dirs.contains(&std::fs::canonicalize(d.join("files")).unwrap()));
    assert!(moved_dirs.contains(&std::fs::canonicalize(d.join("info")).unwrap()));
    assert_eq!(
        std::fs::read_to_string(&targets[1]).unwrap(),
        "keep collision"
    );
    assert_eq!(
        std::fs::read_to_string(&items[1].0.path).unwrap(),
        "payload1"
    );
    assert!(items[1].0.info.exists());
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

#[test]
fn restore_sync_policy_matches_measured_filesystem_thresholds() {
    // ext4 keeps targeted fsync through a full 64-item chunk.
    let d = TestDir::new("restore-policy-ext4");
    let back = d.dir("back");
    let targets: Vec<_> = (0..RESTORE_BATCH_ITEMS)
        .map(|i| back.join(format!("e{i}")))
        .collect();
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();
    assert!(restore_all(&d, &items).iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 0);
    assert!(FSYNC_CALLS.with(|c| c.get()) >= RESTORE_BATCH_ITEMS * 2);
    drop(_g);

    // Btrfs uses targeted fsync below 16 items and switches to syncfs from 16 items up.
    for (count, want_syncfs) in [(BTRFS_SYNCFS_MIN - 1, 0), (BTRFS_SYNCFS_MIN, 4)] {
        let d = TestDir::new("restore-policy-btrfs");
        let back = d.dir("back");
        let targets: Vec<_> = (0..count).map(|i| back.join(format!("b{i}"))).collect();
        let items = fixture_in(&d, &targets);
        let _g = SyncPolicyGuard::magic(BTRFS_MAGIC);
        reset_sync_probes();
        assert!(restore_all(&d, &items).iter().all(Result::is_ok));
        assert_eq!(
            SYNCFS_CALLS.with(|c| c.get()),
            want_syncfs,
            "btrfs count={count}"
        );
        assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
    }

    // XFS keeps syncfs even for small batches because per-file fsync issues a flush per record.
    let d = TestDir::new("restore-policy-xfs");
    let back = d.dir("back");
    let targets: Vec<_> = (0..5).map(|i| back.join(format!("x{i}"))).collect();
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(XFS_MAGIC);
    reset_sync_probes();
    assert!(restore_all(&d, &items).iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 4);
    drop(_g);

    // A mount nobody measured (FUSE, network) keeps syncfs as before.
    let d = TestDir::new("restore-policy-fuse");
    let back = d.dir("back");
    let targets: Vec<_> = (0..BTRFS_SYNCFS_MIN)
        .map(|i| back.join(format!("f{i}")))
        .collect();
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::no_syncfs();
    reset_sync_probes();
    assert!(restore_all(&d, &items).iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 4);
}

#[test]
fn restore_small_batch_syncs_ancestors_created_by_failed_rename() {
    let d = TestDir::new("restore-small-failed-rename-ancestors");
    let base = d.dir("back");
    let targets = vec![
        base.join("new_a/deep").join("x".repeat(300)),
        base.join("new_a/deep/item1"),
    ];
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();

    let results = restore_all(&d, &items);
    assert!(results[0].is_err() && results[1].is_ok());
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);
    let moved_dirs = synced_dirs_in("completed moves");
    for expected in [
        base.clone(),
        base.join("new_a"),
        base.join("new_a/deep"),
        d.join("files"),
        d.join("info"),
    ] {
        let canon = std::fs::canonicalize(&expected).unwrap();
        assert!(
            moved_dirs.contains(&canon),
            "missing fsync for {}",
            canon.display()
        );
    }
    assert_eq!(
        std::fs::read_to_string(&items[0].0.path).unwrap(),
        "payload0"
    );
    assert!(items[0].0.info.exists());
    assert_eq!(std::fs::read_to_string(&targets[1]).unwrap(), "payload1");
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

#[test]
fn restore_small_batch_syncs_ancestors_created_by_partial_mkdir_failure() {
    let d = TestDir::new("restore-small-partial-mkdir-ancestors");
    let base = d.dir("back");
    let targets = vec![
        base.join("partial_a").join("x".repeat(300)).join("item0"),
        base.join("partial_a/sub/item1"),
    ];
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    reset_sync_probes();

    let results = restore_all(&d, &items);
    assert!(results[0].is_err() && results[1].is_ok());
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);
    let moved_dirs = synced_dirs_in("completed moves");
    for expected in [
        base.clone(),
        base.join("partial_a"),
        base.join("partial_a/sub"),
        d.join("files"),
        d.join("info"),
    ] {
        let canon = std::fs::canonicalize(&expected).unwrap();
        assert!(
            moved_dirs.contains(&canon),
            "missing fsync for {}",
            canon.display()
        );
    }
    assert_eq!(
        std::fs::read_to_string(&items[0].0.path).unwrap(),
        "payload0"
    );
    assert!(items[0].0.info.exists());
    assert_eq!(std::fs::read_to_string(&targets[1]).unwrap(), "payload1");
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

#[test]
fn restore_small_batch_makes_nothing_in_a_folder_it_cannot_sync() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("restore-small-unreadable-ancestor");
    let base = d.dir("back");
    let targets = vec![base.join("new_a/item0"), base.join("new_a/item1")];
    let items = fixture_in(&d, &targets);
    let _g = SyncPolicyGuard::magic(EXT4_MAGIC);
    std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o300)).unwrap();
    if File::open(&base).is_ok() {
        return; // Root reads every folder.
    }

    let results = restore_all(&d, &items);
    std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(results.iter().all(Result::is_err));
    assert!(!base.join("new_a").exists());
    assert!(items
        .iter()
        .all(|(item, _)| item.path.exists() && item.info.exists()));
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}
