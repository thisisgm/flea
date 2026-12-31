// Paired Round 3 regression tests for held-merge durability, FAT/sibling/Trash batching, and SyncBatch fd cap.
use super::DestDir;
use crate::backend::collide::{Ask, Question};
use crate::backend::copyfile::test_force_exdev;
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED};
use crate::backend::homerestore::{restore_from_home, SyncBatch};
use crate::backend::hometrash::{
    rename_to_home, set_test_trash_root, test_set_other_filesystem, test_take_pinned_syncs,
};
use crate::backend::mergeapply::{self, Counts, Deferred};
use crate::backend::testdir::TestDir;
use crate::backend::topdirtrash::{test_set_mount_body, test_set_mount_options};
use crate::backend::undo::ItemIdentity;
use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        set_test_trash_root(None);
        test_set_other_filesystem(false);
        test_set_mount_body(None);
        test_set_mount_options(Some(Default::default()));
        test_force_exdev(false);
        durable::test_reset();
    }
}

struct ModeGuard(PathBuf);
impl Drop for ModeGuard {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

fn merge_policy_with(src_top: &Path, held_dest: &Path, real_top: &Path, inner_mode: &str) -> crate::backend::collide::Policy {
    let mut seen = HashMap::new();
    seen.insert(src_top.to_path_buf(), ItemIdentity::inspect(real_top).unwrap());
    let outer = Question {
        id: 19,
        dest: held_dest.to_path_buf(),
        seen,
        twins: Default::default(),
        menu: None,
        fat: None,
    };
    let paths = vec![src_top.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, held_dest, None));
    Ask { word: Some("merge".into()), id: 19, inner: Some(inner_mode.into()), fat: None }
        .policy(Some(q), held_dest)
        .inner()
}

fn merge_policy(src_top: &Path, held_dest: &Path, real_top: &Path) -> crate::backend::collide::Policy {
    merge_policy_with(src_top, held_dest, real_top, "replace")
}

// Paired R3-1A: durable non-batch_syncfs Copy into existing held trip with missing new/sub/file + fail_dirs
// must report DIR_UNCONFIRMED (not ok=true) because new and sub must be confirmed before trip.
#[test]
fn held_merge_copy_missing_subtree_reports_dir_unconfirmed_on_dir_sync_failure() {
    let _g = Guard;
    let d = TestDir::new("held-merge-copy-subtree-fail");
    let dest = d.dir("dest");
    d.dir("dest/trip");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/new/sub");
    d.file("src/trip/new/sub/file.txt", "nested payload");
    durable::test_mark_durable(&dest);
    durable::test_set_fail_dirs(true);
    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let inner = merge_policy(&src_top, held.at(), &dest.join("trip"));
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    assert!(ctx.durable && !ctx.batch_syncfs);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), false, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect("copy itself lands before final dir confirmation");
    assert_eq!(counts.merged, 3, "new, sub, and file.txt copied");

    let fin = durable::finish(1, &tx, &mut ctx, held.at(), counts.merged);
    assert!(!fin.ok, "failed directory sync on new/sub/trip must NOT report ok=true");
    assert_eq!(fin.note, DIR_UNCONFIRMED);
}

// Paired R3-1B: forced-EXDEV staged Move into existing held trip/child where child dir sync fails (0o300)
// and trip dir sync succeeds (0o700) must fail with DIR_UNCONFIRMED and keep the source file intact.
#[test]
fn held_merge_exdev_move_failed_child_sync_preserves_source_when_parent_syncs() {
    let _g = Guard;
    let d = TestDir::new("held-merge-child-sync-fail");
    let dest = d.dir("dest");
    d.dir("dest/trip/child");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/child");
    let src_file = d.file("src/trip/child/item.txt", "must survive");
    durable::test_mark_durable(&dest);
    test_force_exdev(true);

    let child_dir = dest.join("trip/child");
    std::fs::set_permissions(&child_dir, std::fs::Permissions::from_mode(0o300)).unwrap();
    let _restore_mode = ModeGuard(child_dir.clone());

    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let inner = merge_policy(&src_top, held.at(), &dest.join("trip"));
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    assert!(ctx.durable && !ctx.batch_syncfs);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    let res = mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    );
    let err = res.expect_err("failed child directory sync must fail the move");
    assert!(err.msg.contains(DIR_UNCONFIRMED), "expected DIR_UNCONFIRMED, got: {}", err.msg);
    assert_eq!(counts.merged, 0, "unconfirmed staged file must not count as moved");
    assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "must survive", "source file must remain intact");
}

// Paired R3-2A: 64 small single-link files in one existing held merge folder with forced EXDEV + batch_syncfs=true
// must issue exactly 1 syncfs (not 64) and remove sources only after syncfs + folder confirmation.
#[test]
fn held_merge_64_files_fat_batch_syncfs_issues_one_syncfs() {
    let _g = Guard;
    let d = TestDir::new("held-merge-fat-64");
    let dest = d.dir("dest");
    d.dir("dest/trip");
    let src_top = d.dir("src/trip");
    for i in 0..64 {
        d.file(&format!("src/trip/f{i:02}.txt"), &format!("payload-{i}"));
    }
    durable::test_mark_durable(&dest);
    test_force_exdev(true);
    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let inner = merge_policy(&src_top, held.at(), &dest.join("trip"));
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    ctx.batch_syncfs = true;
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect("64-file FAT held merge succeeds");
    assert_eq!(counts.merged, 64);
    assert_eq!(durable::test_syncfs_count(), 1, "64 files in one held FAT merge must issue 1 syncfs, not 64");
    assert_eq!(durable::test_counts().0, 0, "batch_syncfs skips per-file fsyncs");
    assert_eq!(durable::test_counts().1, 1, "one coalesced directory fsync for the 64-file batch");
    let order = durable::test_order();
    let syncfs_at = order.iter().position(|s| s == "syncfs").expect("syncfs logged");
    let dir_at = order.iter().position(|s| s == "dir").expect("dir fsync logged");
    let first_remove = order.iter().position(|s| s == "remove").expect("source removals logged");
    assert!(syncfs_at < dir_at && dir_at < first_remove, "confirm before source removal: {order:?}");
    assert!(!src_top.exists(), "emptied source folder removed");
    for i in 0..64 {
        assert_eq!(std::fs::read_to_string(dest.join(format!("trip/f{i:02}.txt"))).unwrap(), format!("payload-{i}"));
    }
}

// Paired R3-2B: same-device durable merge of 10 siblings into one existing held subfolder coalesces parent fsync
// to 1 per distinct parent (not N per N siblings).
#[test]
fn held_same_device_durable_merge_coalesces_parent_fsync() {
    let _g = Guard;
    let d = TestDir::new("held-merge-samedev-coalesce");
    let dest = d.dir("dest");
    d.dir("dest/trip/sub");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/sub");
    for i in 0..10 {
        d.file(&format!("src/trip/sub/f{i}.txt"), &format!("same-{i}"));
    }
    // Keep one colliding file skipped so src/trip/sub stays present for durable::finish.
    d.file("src/trip/sub/stay.txt", "src-stay");
    d.file("dest/trip/sub/stay.txt", "dst-stay");
    durable::test_mark_durable(&dest);
    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let inner = merge_policy_with(&src_top, held.at(), &dest.join("trip"), "skip");
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect("same-device durable merge succeeds");
    assert_eq!(counts.merged, 10);
    assert_eq!(durable::test_counts().1, 0, "parent fsyncs must coalesce until final finish, not run per rename");
    let fin = durable::finish(1, &tx, &mut ctx, held.at(), counts.merged);
    assert!(fin.ok && fin.note.is_empty());
    // Exactly 2 distinct parent directories touched: dest/trip/sub (pinned) and src/trip/sub.
    assert_eq!(durable::test_counts().1, 2, "expected 1 fsync per distinct parent (dst sub + src sub)");
}

// Paired R3-2C: 10 nested held Trash Replaces in one Deferred session coalesce to 1 pinned parent fsync at settle
// (both home Trash and topdir Trash), not 10 per-item fsyncs.
#[test]
fn deferred_nested_held_replaces_coalesce_pinned_parent_sync() {
    let _g = Guard;
    let d = TestDir::new("held-deferred-trash-coalesce");
    let home_trash = d.dir("home-trash");
    let top = d.dir("vol").canonicalize().unwrap();
    d.dir("vol/dest/a/b");
    set_test_trash_root(Some(home_trash));
    let real_b = top.join("dest/a/b");
    let real_b_id = {
        let m = real_b.metadata().unwrap();
        (m.dev(), m.ino())
    };
    let held = DestDir::recorded(&top.join("dest")).unwrap();
    let cancel = AtomicBool::new(false);

    // Home Trash: 10 siblings in held a/b under one Deferred session.
    for i in 0..10 {
        d.file(&format!("vol/dest/a/b/h{i}.txt"), "home");
    }
    let _ = test_take_pinned_syncs();
    let mut deferred = Deferred::begin();
    let mut steps = Vec::new();
    for i in 0..10 {
        deferred.trash_one(&held.at().join(format!("a/b/h{i}.txt")), &cancel).expect("home trashed");
    }
    assert!(test_take_pinned_syncs().is_empty(), "home Trash Replace must defer pinned parent sync until settle");
    deferred.settle(&mut steps).expect("deferred settle");
    assert_eq!(test_take_pinned_syncs(), vec![real_b_id], "expected 1 coalesced pinned sync at settle for 10 home Replaces");

    // Topdir Trash: 10 siblings in held a/b under one Deferred session.
    test_set_other_filesystem(true);
    test_set_mount_body(Some(format!("29 22 259:1 / {} rw - ext4 /dev/loop0 rw\n", top.display())));
    for i in 0..10 {
        d.file(&format!("vol/dest/a/b/t{i}.txt"), "topdir");
    }
    let _ = test_take_pinned_syncs();
    let mut deferred = Deferred::begin();
    for i in 0..10 {
        deferred.trash_one(&held.at().join(format!("a/b/t{i}.txt")), &cancel).expect("topdir trashed");
    }
    assert!(test_take_pinned_syncs().is_empty(), "topdir Trash Replace must defer pinned parent sync until settle");
    deferred.settle(&mut steps).expect("deferred settle");
    assert_eq!(test_take_pinned_syncs(), vec![real_b_id], "expected 1 coalesced pinned sync at settle for 10 topdir Replaces");
}

// Paired R3-3: SyncBatch/RestoreBatch enforces a hard open directory descriptor cap (<= 64) across > 64
// distinct restored held directories while still syncing every single directory cleanly.
#[test]
fn homerestore_sync_batch_bounds_open_dir_fds_at_64() {
    let _g = Guard;
    let d = TestDir::new("held-syncbatch-fd-cap");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    let held = DestDir::recorded(&dest).unwrap();

    const COUNT: usize = 100;
    let mut entries = Vec::with_capacity(COUNT);
    let mut expected_ids = BTreeSet::new();
    let (mut unsynced, mut durable_flag) = (BTreeSet::new(), None);
    for i in 0..COUNT {
        let sub = d.dir(&format!("dest/d{i:03}"));
        let m = sub.metadata().unwrap();
        expected_ids.insert((m.dev(), m.ino()));
        d.file(&format!("dest/d{i:03}/f.txt"), &format!("val-{i}"));
        let entry = rename_to_home(&held.at().join(format!("d{i:03}/f.txt")), &mut unsynced, &mut durable_flag)
            .expect("handled")
            .expect("trashed");
        entries.push(entry);
    }

    let _ = test_take_pinned_syncs();
    let baseline = durable::test_open_under(&dest);
    let mut peak_extra = 0usize;
    let batch = SyncBatch::open();
    for entry in &entries {
        restore_from_home(entry).expect("handled").expect("restored");
        let extra = durable::test_open_under(&dest).saturating_sub(baseline);
        peak_extra = peak_extra.max(extra);
    }
    batch.close().expect("sync batch close");

    assert!(peak_extra <= 64, "SyncBatch held {peak_extra} simultaneous open dir fds (cap is 64)");
    assert_eq!(durable::test_open_under(&dest), baseline, "all SyncBatch dir fds closed on drop");
    let synced: BTreeSet<(u64, u64)> = test_take_pinned_syncs().into_iter().collect();
    for id in &expected_ids {
        assert!(synced.contains(id), "missing pinned dir sync for restored parent {id:?}");
    }
}
