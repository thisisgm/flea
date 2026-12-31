// Paired Round 5 regression tests: Deferred Replace peak fds, 0300 put-back truncation,
// MergeDone cancellation/retry independence, PinnedDirs peak 64 & live staged move spill,
// and final close directory settlement plus last-touch invalidation on spill.
use super::super::DestDir;
use super::{merge_policy_full, Guard, ModeGuard};
use crate::backend::collide::{Policy, STILL_IN_TRASH};
use crate::backend::copyfile::{move_cross_device_checked, test_after_link, test_force_exdev, Progress};
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED, EIO};
use crate::backend::hometrash::set_test_trash_root;
use crate::backend::menu_actions::Selected;
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;

// Paired R5-1: 65 distinct nested held Replace parents under one Deferred
// session must reserve capacity before opening and keep peak open dir fds strictly <= 64.
#[test]
fn r5_deferred_held_replace_65_nested_parents_peak_fds_at_most_64() {
    let _g = Guard;
    let d = TestDir::new("r5-deferred-peak-65");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    for i in 0..65 {
        d.dir(&format!("dest/p{i:02}"));
        d.file(&format!("dest/p{i:02}/item.txt"), "old");
    }
    let held = DestDir::recorded(&dest).unwrap();
    let baseline = durable::test_open_under(&dest);
    durable::test_track_peak_under(Some(dest.clone()));
    let mut deferred = Deferred::begin();
    let mut steps = Vec::new();
    let cancel = AtomicBool::new(false);
    for i in 0..65 {
        let item = held.at().join(format!("p{i:02}/item.txt"));
        let real = dest.join(format!("p{i:02}/item.txt"));
        replacing_deferred(&item, &mut steps, &mut deferred, &cancel, |_| {
            std::fs::write(&real, "new").unwrap();
            Ok(())
        })
        .expect("replace succeeds");
    }
    deferred.settle(&mut steps).expect("deferred settle succeeds");
    let peak = durable::test_take_peak_open().saturating_sub(baseline);
    assert!(peak <= 64, "Deferred held Replace peak open dir fds exceeded 64: {peak}");
    assert_eq!(durable::test_open_under(&dest), baseline, "all pinned fds closed after settle");
}

// Paired R5-2: completed put-back into a 0300 parent (O_PATH -> EBADF on lone sync)
// must truncate Step::Trashed, leave Trash empty, avoid STILL_IN_TRASH, and surface sync failure.
#[test]
fn r5_completed_put_back_0300_parent_truncates_step_and_surfaces_sync_error() {
    let _g = Guard;
    let d = TestDir::new("r5-putback-0300");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash.clone()));
    let dest = d.dir("dest");
    let locked = d.dir("dest/locked");
    let _restore_locked = ModeGuard(locked.clone());
    let file = d.file("dest/locked/a.txt", "original bytes");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();

    let held = DestDir::recorded(&dest).unwrap();
    let mut deferred = Deferred::begin();
    let mut steps = Vec::new();
    let cancel = AtomicBool::new(false);
    let err = replacing_deferred(&held.at().join("locked/a.txt"), &mut steps, &mut deferred, &cancel, |_| {
        Err(FleaError { where_: "transfer".into(), path: "a.txt".into(), msg: "simulated land failure".into() })
    })
    .expect_err("landing failed");

    assert_eq!(std::fs::read_to_string(&file).unwrap(), "original bytes", "old bytes must be back");
    assert_eq!(std::fs::read_dir(home_trash.join("files")).unwrap().count(), 0, "Trash files/ must be empty");
    assert_eq!(std::fs::read_dir(home_trash.join("info")).unwrap().count(), 0, "Trash info/ must be empty");
    assert!(steps.is_empty(), "completed put-back must truncate Step::Trashed, got: {steps:?}");
    assert!(!err.msg.contains(STILL_IN_TRASH), "completed put-back must not claim STILL_IN_TRASH: {}", err.msg);
    assert!(err.msg.contains("confirm"), "sync confirmation failure must be visible: {}", err.msg);
}

// Paired R5-3A: cancelled last top-level Copy merge with a 0300 parent settle error
// must emit MergeDone with cancelled=true, failed=0, empty retry, and visible confirmation error.
#[test]
fn r5_cancelled_copy_merge_with_0300_settle_error_emits_cancelled_no_retry() {
    let _g = Guard;
    let d = TestDir::new("r5-cancel-merge-0300");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let locked = d.dir("dest/trip/locked");
    let _restore_locked = ModeGuard(locked.clone());
    d.file("dest/trip/locked/a", "old-a");
    d.file("dest/trip/locked/b", "old-b");
    let src_top = d.dir("src/trip");
    let src_locked = d.dir("src/trip/locked");
    let t1 = d.file("t1", "target-1");
    let t2 = d.file("t2", "target-2");
    symlink(&t1, src_locked.join("a")).unwrap();
    symlink(&t2, src_locked.join("b")).unwrap();

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_hook = Arc::clone(&cancel);
    test_after_link(move |_| cancel_hook.store(true, Ordering::Relaxed));

    run_transfer_checked(101, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    let done = rx
        .iter()
        .find_map(|msg| match msg {
            OpMsg::MergeDone { ok, failed, skipped, cancelled, retry, durable, note, merged, .. } => {
                Some((ok, failed, skipped, cancelled, retry, durable, note, merged))
            }
            _ => None,
        })
        .expect("MergeDone emitted");
    assert!(done.3, "cancelled Copy merge with 0300 settle error must emit cancelled=true: {done:?}");
    assert_eq!(done.1, 0, "must not count settle-error cancel as a failed item: {done:?}");
    assert!(done.4.is_empty(), "must not queue retry on cancelled merge: {done:?}");
    assert_eq!(done.7, 1, "first replaced child merged before cancel: {done:?}");
    assert!(!done.5, "confirmation sync failure must keep durable=false: {done:?}");
    assert!(done.6.contains(DIR_UNCONFIRMED) && done.6.contains(": "), "exact confirmation error must surface: {done:?}");
}

// Paired R5-3B: completed same-device Move merge removing emptied top source
// with 0300 settle-only error must not queue already-moved source for retry; and file_failed
// must not suppress the exact deferred confirmation error in MergeDone.
#[test]
fn r5_completed_move_merge_emptied_source_with_settle_error_no_retry() {
    let _g = Guard;
    let d = TestDir::new("r5-move-merge-0300");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let locked = d.dir("dest/trip/locked");
    let _restore_locked = ModeGuard(locked.clone());
    d.file("dest/trip/locked/a.txt", "old-a");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/locked");
    d.file("src/trip/locked/a.txt", "new-a");

    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));

    run_transfer_checked(102, true, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks);
    let done = rx
        .iter()
        .find_map(|msg| match msg {
            OpMsg::MergeDone { ok, failed, retry, durable, note, .. } => Some((ok, failed, retry, durable, note)),
            _ => None,
        })
        .expect("MergeDone emitted");
    assert!(!src_top.exists(), "emptied top source must be removed");
    assert_eq!(done.0, 1, "completed Move merge must report ok=1: {done:?}");
    assert_eq!(done.1, 0, "settle-only error must not mark already-moved top source failed: {done:?}");
    assert!(done.2.is_empty(), "already-moved source must NOT be queued for retry: {done:?}");
    assert!(!done.3, "settle error must keep durable=false: {done:?}");
    assert!(done.4.contains(DIR_UNCONFIRMED) && done.4.contains(": "), "exact confirmation error must surface: {done:?}");
}

// Paired R5-3C: outer opsreq.rs deferred session with file_failed=true must NOT
// suppress the exact confirmation error in TransferDone.note.
#[test]
fn r5_outer_opsreq_session_preserves_confirmation_error_when_file_failed() {
    let _g = Guard;
    let d = TestDir::new("r5-outer-opsreq-file-failed");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest2 = d.dir("dest2").canonicalize().unwrap();
    let locked2 = d.dir("dest2/locked");
    let _restore_locked2 = ModeGuard(locked2.clone());
    d.file("dest2/locked/a", "old");
    let src2_dir = d.dir("src2_dir");
    let src_link = src2_dir.join("a");
    let t = d.file("t_file_fail", "target");
    symlink(&t, &src_link).unwrap();
    let extra = d.file("src2_dir/extra.txt", "fails file fsync");

    durable::test_mark_durable(&dest2);
    durable::test_set_fail_files(true);
    let held2 = DestDir::recorded(&dest2).unwrap();
    let held_locked2 = held2.at().join("locked");
    let mut seen2 = std::collections::HashMap::new();
    seen2.insert(src_link.clone(), crate::backend::undo::ItemIdentity::inspect(&dest2.join("locked/a")).unwrap());
    let q2 = crate::backend::collide::Question {
        id: 42, dest: held_locked2.clone(), seen: seen2, twins: Default::default(), menu: None, fat: None,
    };
    let policy2 = crate::backend::collide::Ask {
        word: Some("replace".into()), id: 42, inner: None, fat: None,
    }
    .policy(Some(q2), &held_locked2);
    std::fs::set_permissions(&locked2, std::fs::Permissions::from_mode(0o300)).unwrap();
    let checks2 = TransferChecks { selection: None, destination: None, collision: policy2 };
    let (tx2, rx2) = channel();
    run_transfer_checked(
        103,
        false,
        vec![src_link.exact_text().into_owned(), extra.exact_text().into_owned()],
        held_locked2,
        Arc::new(AtomicBool::new(false)),
        tx2,
        checks2,
    );
    let done2 = rx2
        .iter()
        .find_map(|msg| match msg {
            OpMsg::TransferDone { durable, note, .. } => Some((durable, note)),
            _ => None,
        })
        .expect("TransferDone emitted");
    assert!(!done2.0, "durable must be false");
    assert!(
        done2.1.contains(DIR_UNCONFIRMED) && done2.1.contains(": "),
        "outer opsreq session must preserve exact confirmation error even when file_failed=true: {done2:?}"
    );
}

// Paired R5-4: PinnedDirs with 63 nested ancestors + 1 unrelated child `other`
// + queued ordinary touch admitting the 64th descendant must stay strictly <= 64 open dir fds.
#[test]
fn r5_pinned_dirs_63_ancestors_plus_other_and_ordinary_touch_peak_at_most_64() {
    let _g = Guard;
    let d = TestDir::new("r5-pinned-peak-63-plus-other");
    let dest = d.dir("dest");
    let other = d.dir("dest/other");
    let extra = d.dir("extra_touch");
    let mut chain = Vec::with_capacity(64);
    let mut rel = PathBuf::new();
    for i in 1..=64 {
        rel.push(format!("a{i:02}"));
        let full = dest.join(&rel);
        std::fs::create_dir(&full).unwrap();
        chain.push((full, rel.clone()));
    }
    let held = DestDir::recorded(&dest).unwrap();
    let baseline = durable::test_open_under(&dest);
    durable::test_mark_durable(&dest);
    let mut ctx = Durability::begin(held.at());
    for (real, r) in &chain[..63] {
        ctx.touch_pinned_path(real, &held.at().join(r));
    }
    ctx.touch_pinned_path(&other, &held.at().join("other"));
    ctx.touch(&extra);

    durable::test_track_peak_under(Some(dest.clone()));
    let (real64, rel64) = &chain[63];
    ctx.touch_pinned_path(real64, &held.at().join(rel64));
    ctx.flush_dirs().expect("flush succeeds");
    let peak = durable::test_take_peak_open().saturating_sub(baseline);
    assert!(peak <= 64, "PinnedDirs peak open dir fds exceeded 64: {peak}");
}

// Paired R5-5: durable non-FUSE held destination renaming 1 regular file
// from an unrelated same-device parent, then moving a cross-device directory with 64 empty child
// folders into the same held destination must succeed with source removed (no injected fault).
#[test]
fn r5_mixed_move_same_dev_rename_then_staged_64_child_dir_succeeds() {
    let _g = Guard;
    let d = TestDir::new("r5-mixed-move-64-children");
    let dest = d.dir("dest").canonicalize().unwrap();
    let src_parent = d.dir("src_same");
    let src_file = d.file("src_same/one.txt", "same-dev file");
    let src_tree = d.dir("src_tree/folder");
    for i in 0..64 {
        d.dir(&format!("src_tree/folder/c{i:02}"));
    }

    durable::test_mark_durable(&dest);
    test_force_exdev(true);
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: Policy::default() };
    let (tx, rx) = channel();
    run_transfer_checked(
        104,
        true,
        vec![src_file.exact_text().into_owned(), src_tree.exact_text().into_owned()],
        dest.clone(),
        Arc::new(AtomicBool::new(false)),
        tx,
        checks,
    );
    let done = rx
        .iter()
        .find_map(|msg| match msg {
            OpMsg::TransferDone { ok, failed, durable, note, .. } => Some((ok, failed, durable, note)),
            _ => None,
        })
        .expect("TransferDone emitted");
    assert_eq!(done, (2, 0, true, String::new()), "mixed move with 64 staged children must succeed: {done:?}");
    assert!(!src_tree.exists(), "source directory must be removed after clean staged move");
    assert!(src_parent.exists() && dest.join("one.txt").is_file());
    for i in 0..64 {
        assert!(dest.join(format!("folder/c{i:02}")).is_dir(), "child c{i:02} missing");
    }

    // Also verify staged 64-child directory move succeeds even when an unrelated ordinary touch IS queued in `touched`.
    let dest2 = d.dir("dest2").canonicalize().unwrap();
    let unrelated = d.dir("unrelated_touched");
    let src_tree2 = d.dir("src_tree2/folder2");
    for i in 0..64 {
        d.dir(&format!("src_tree2/folder2/c{i:02}"));
    }
    durable::test_mark_durable(&dest2);
    let held2 = DestDir::recorded(&dest2).unwrap();
    let mut ctx = Durability::begin(held2.at());
    ctx.touch(&unrelated);
    let cancel = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, tree: None, partial: None,
        manifest: None, durability: Some(&mut ctx), for_move: true, copied_entries: 0,
    };
    move_cross_device_checked(&src_tree2, &held2.at().join("folder2"), &mut p)
        .unwrap_or_else(|e| panic!("staged 64-child move with queued ordinary touch failed: {}", e.error.msg));
    ctx.flush_dirs().expect("final flush succeeds");
    assert!(!src_tree2.exists(), "source tree removed");
}

// Paired R5-6A: finish must still attempt remaining dirty dir flushes when
// settle_held fails with syncfs EIO (or prior sticky unsettled).
#[test]
fn r5_finish_settles_remaining_dirs_after_syncfs_eio() {
    let _g = Guard;
    let d = TestDir::new("r5-finish-eio-dirs");
    let dest = d.dir("dest");
    let ind = d.dir("dest/ind");
    let held_file_path = d.file("dest/small.txt", "data");
    durable::test_mark_durable(&dest);
    let mut ctx = Durability::begin(&dest);
    ctx.batch_syncfs = true;
    let f_ind = std::fs::File::open(&ind).unwrap();
    ctx.touch_pinned_file(&f_ind, &ind);
    ctx.hold(std::fs::File::open(&held_file_path).unwrap(), 4);
    ctx.note_file_failed();
    durable::test_reset_counts();
    durable::test_set_syncfs_errno(EIO);
    let (tx, _rx) = channel();
    let fin = durable::finish(71, &tx, &mut ctx, &dest, 0);
    durable::test_set_syncfs_errno(0);
    assert!(!fin.ok, "syncfs EIO + file_failed must keep ok=false");
    assert!(durable::test_counts().1 >= 1, "remaining dirty independent pin must still flush on syncfs EIO");

    // Also verify a prior sticky unsettled still flushes remaining dirty dirs on flush_dirs().
    durable::test_reset_counts();
    let mut ctx_sticky = Durability::begin(&dest);
    ctx_sticky.batch_syncfs = true;
    ctx_sticky.hold(std::fs::File::open(&held_file_path).unwrap(), 4);
    durable::test_set_syncfs_errno(EIO);
    assert!(ctx_sticky.flush_dirs().is_err());
    durable::test_set_syncfs_errno(0);
    let f_ind2 = std::fs::File::open(&ind).unwrap();
    ctx_sticky.touch_pinned_file(&f_ind2, &ind);
    durable::test_reset_counts();
    assert!(ctx_sticky.flush_dirs().is_err(), "sticky unsettled keeps returning Err");
    assert!(durable::test_counts().1 >= 1, "sticky unsettled must still attempt remaining dir flushes");
}

// Paired R5-6B: spill retirement of touched dir D must invalidate Durability::last
// so a subsequent touch(D) is not suppressed and catches a finish fault on D.
#[test]
fn r5_spill_retirement_invalidates_last_touch_so_second_touch_syncs() {
    let _g = Guard;
    let d = TestDir::new("r5-spill-last-touch");
    let dest = d.dir("dest");
    let target_d = d.dir("dest/d_reused");
    let d_meta = target_d.metadata().unwrap();
    durable::test_mark_durable(&dest);
    let mut ctx2 = Durability::begin(&dest);
    ctx2.touch(&target_d);
    for i in 0..65 {
        let u = d.dir(&format!("dest/u{i:02}"));
        let fu = std::fs::File::open(&u).unwrap();
        ctx2.touch_pinned_file(&fu, &u);
    }
    d.file("dest/d_reused/after_spill.txt", "modified");
    ctx2.touch(&target_d);
    durable::test_set_fail_dir_id(Some((d_meta.dev(), d_meta.ino())));
    let (tx, _rx) = channel();
    let fin2 = durable::finish(72, &tx, &mut ctx2, &dest, 1);
    assert!(!fin2.ok && fin2.note == DIR_UNCONFIRMED, "second touch(D) after spill must not be suppressed by stale last: {:?}", (fin2.ok, fin2.note));
}
