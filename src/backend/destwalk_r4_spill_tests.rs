// Paired Round 4 regression tests (part 2): PinnedDirs spill order, 0300 parent spill error propagation, and rmdir bookkeeping.
use super::super::DestDir;
use super::{merge_policy_full, Guard, ModeGuard};
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED};
use crate::backend::hometrash::{rename_to_home, set_test_trash_root, test_take_pinned_syncs};
use crate::backend::mergeapply::{self, Counts};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal, Step};
use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;

// Paired R4-3B: PinnedDirs filled with trip + 63 other parents, then touching trip/child must NOT sync trip first.
#[test]
fn r4_pinned_dirs_keeps_ancestor_unflushed_when_spilling_for_child() {
    let _g = Guard;
    let d = TestDir::new("r4-pinned-spill-order");
    let dest = d.dir("dest");
    let trip = d.dir("dest/trip");
    let child = d.dir("dest/trip/child");
    let mut others = Vec::with_capacity(63);
    for i in 0..63 {
        others.push(d.dir(&format!("dest/u{i:02}")));
    }
    durable::test_mark_durable(&dest);
    let mut ctx = Durability::begin(&dest);
    let f_trip = std::fs::File::open(&trip).unwrap();
    ctx.touch_pinned_file(&f_trip, &trip);
    for u in &others {
        let fu = std::fs::File::open(u).unwrap();
        ctx.touch_pinned_file(&fu, u);
    }
    let baseline = durable::test_open_under(&dest);
    let f_child = std::fs::File::open(&child).unwrap();
    ctx.touch_pinned_file(&f_child, &child);
    let open_after = durable::test_open_under(&dest).saturating_sub(baseline);
    assert!(open_after <= 64, "open fds must stay <= 64: {open_after}");
    assert_eq!(durable::test_counts().1, 63, "spill must evict the 63 unrelated dirs and keep trip unflushed for trip/child");
    ctx.flush_dirs().expect("flush child then trip");
    assert_eq!(durable::test_counts().1, 65, "trip/child and trip flush after spill");
}

// Paired R4-4: writable searchable 0300 parent (O_PATH -> EBADF) forced through a 64-parent spill
// surfaces the sync error in Restore (full and partial completion) and Deferred Replace while draining continues.
#[test]
fn r4_0300_parent_spill_surfaces_sync_error_and_continues_draining() {
    let _g = Guard;
    let d = TestDir::new("r4-0300-spill-error");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    let locked = d.dir("dest/locked");
    let _restore_locked = ModeGuard(locked.clone());
    d.file("dest/locked/a.txt", "locked payload");
    let held = DestDir::recorded(&dest).unwrap();
    let (mut unsynced, mut durable_flag) = (BTreeSet::new(), None);
    let locked_entry = rename_to_home(&held.at().join("locked/a.txt"), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    let mut readable_ids = BTreeSet::new();
    // Journal reverses steps from back to front, so put locked_entry LAST so it restores FIRST and spills across r00..r63.
    let mut steps = Vec::with_capacity(65);
    for i in 0..64 {
        let dir = d.dir(&format!("dest/r{i:02}"));
        readable_ids.insert((dir.metadata().unwrap().dev(), dir.metadata().unwrap().ino()));
        d.file(&format!("dest/r{i:02}/f.txt"), "ok");
        let entry = rename_to_home(&held.at().join(format!("r{i:02}/f.txt")), &mut unsynced, &mut durable_flag).unwrap().unwrap();
        steps.push(Step::Trashed(entry));
    }
    steps.push(Step::Trashed(locked_entry));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();

    // Full completion: all 65 items restore, all 64 readable dirs sync, Journal surfaces EBADF without re-queueing moved items.
    let _ = test_take_pinned_syncs();
    let mut journal = Journal::new();
    journal.push(Entry { op: "trash".into(), steps });
    let err = journal.undo_with_progress(None).expect_err("0300 parent EBADF across 64-parent spill must surface");
    assert!(err.error.msg.contains("confirm"), "expected confirmation error, got: {}", err.error.msg);
    let synced: BTreeSet<(u64, u64)> = test_take_pinned_syncs().into_iter().collect();
    for id in &readable_ids {
        assert!(synced.contains(id), "draining must continue for readable parent {id:?}");
    }
    assert!(journal.undo_with_progress(None).is_err(), "already-moved items must not remain queued as retryable");
    assert_eq!(std::fs::read_to_string(dest.join("locked/a.txt")).unwrap(), "locked payload");

    // Partial completion: 65 items restore (including 0300 spill) then 66th collides -> error reports BOTH and keeps only colliding item.
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut p_steps = Vec::new();
    let taken_dir = d.dir("dest/taken");
    d.file("dest/taken/t.txt", "trashed");
    let e_taken = rename_to_home(&held.at().join("taken/t.txt"), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    d.file("dest/taken/t.txt", "blocker");
    // Journal reverses steps in reverse order: put colliding step FIRST (last), r00..r63 middle, locked LAST (first -> spills!).
    p_steps.push(Step::Trashed(e_taken));
    for i in 0..64 {
        let entry = rename_to_home(&held.at().join(format!("r{i:02}/f.txt")), &mut unsynced, &mut durable_flag).unwrap().unwrap();
        p_steps.push(Step::Trashed(entry));
    }
    let e_lock = rename_to_home(&held.at().join("locked/a.txt"), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    p_steps.push(Step::Trashed(e_lock));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o300)).unwrap();
    let _ = test_take_pinned_syncs();
    let mut journal2 = Journal::new();
    journal2.push(Entry { op: "trash".into(), steps: p_steps });
    let fail = journal2.undo_with_progress(None).expect_err("partial restore must fail");
    assert!(fail.error.msg.contains("confirm"), "partial completion must also surface sync error: {}", fail.error.msg);
    let synced2: BTreeSet<(u64, u64)> = test_take_pinned_syncs().into_iter().collect();
    for id in &readable_ids {
        assert!(synced2.contains(id), "partial completion must keep draining readable parents");
    }
    std::fs::remove_file(taken_dir.join("t.txt")).unwrap();
    journal2.undo().expect("retrying only the unmoved colliding item succeeds");
    assert_eq!(std::fs::read_to_string(taken_dir.join("t.txt")).unwrap(), "trashed");

    // Deferred Replace through merge_folder with 0300 parent + 64 readable parents surfaces sync error.
    let m_dest = d.dir("mdest");
    let m_locked = d.dir("mdest/trip/locked");
    let _restore_mlocked = ModeGuard(m_locked.clone());
    d.file("mdest/trip/locked/x.txt", "old-locked");
    let m_src = d.dir("msrc/trip");
    d.dir("msrc/trip/locked");
    d.file("msrc/trip/locked/x.txt", "new-locked");
    for i in 0..64 {
        d.dir(&format!("mdest/trip/d{i:02}"));
        d.file(&format!("mdest/trip/d{i:02}/x.txt"), "old");
        d.dir(&format!("msrc/trip/d{i:02}"));
        d.file(&format!("msrc/trip/d{i:02}/x.txt"), "new");
    }
    std::fs::set_permissions(&m_locked, std::fs::Permissions::from_mode(0o300)).unwrap();
    let m_held = DestDir::recorded(&m_dest).unwrap();
    let inner = merge_policy_full(&m_src, m_held.at(), &m_dest.join("trip"), "replace").inner();
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(m_held.at());
    let mut counts = Counts::default();
    let mut m_steps = Vec::new();
    mergeapply::merge_folder(
        3, &m_src, &m_held.at().join("trip"), m_held.at(), false, &inner, &mut m_steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect("all replacements landed while sync error is recorded for finish");
    let fin = durable::finish(3, &tx, &mut ctx, m_held.at(), counts.merged);
    assert!(!fin.ok && fin.note.contains(DIR_UNCONFIRMED), "Deferred 0300 parent EBADF across 64-parent spill must surface: {:?}", (fin.ok, fin.note));
    assert_eq!(counts.merged, 65, "all replacements landed while sync error surfaced");
}

// Paired R4-5: emptying a source subdir (rmdir) during merge must NOT cause spurious DIR_UNCONFIRMED at finish,
// while still preserving any earlier destination sync failure.
#[test]
fn r4_emptied_source_rmdir_retires_removed_dir_and_preserves_dest_failure() {
    let _g = Guard;
    let d = TestDir::new("r4-rmdir-bookkeeping");
    let dest = d.dir("dest");
    d.dir("dest/trip/sub");
    let src_top = d.dir("src/trip");
    d.dir("src/trip/sub");
    d.file("src/trip/sub/a.txt", "only file");
    durable::test_mark_durable(&dest);
    let held = DestDir::recorded(&dest).unwrap();
    let inner = merge_policy_full(&src_top, held.at(), &dest.join("trip"), "replace").inner();
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    mergeapply::merge_folder(
        1, &src_top, &held.at().join("trip"), held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect("emptied merge succeeds");
    assert!(!src_top.exists(), "emptied source dir removed");
    let fin = durable::finish(1, &tx, &mut ctx, held.at(), counts.merged);
    assert!(fin.ok && fin.note.is_empty(), "emptied source rmdir must not cause spurious DIR_UNCONFIRMED: {:?}", (fin.ok, fin.note));

    // Destination failure must NOT be cleared by source rmdir.
    durable::test_reset_counts();
    let dest2 = d.dir("dest2");
    let sub2 = d.dir("dest2/trip/sub");
    let sub2_id = (sub2.metadata().unwrap().dev(), sub2.metadata().unwrap().ino());
    let src2 = d.dir("src2/trip");
    d.dir("src2/trip/sub");
    d.file("src2/trip/sub/b.txt", "dest fails");
    durable::test_mark_durable(&dest2);
    durable::test_set_fail_dir_id(Some(sub2_id));
    let held2 = DestDir::recorded(&dest2).unwrap();
    let inner2 = merge_policy_full(&src2, held2.at(), &dest2.join("trip"), "replace").inner();
    let mut ctx2 = Durability::begin(&dest2);
    let mut counts2 = Counts::default();
    let mut steps2 = Vec::new();
    mergeapply::merge_folder(
        2, &src2, &held2.at().join("trip"), held2.at(), true, &inner2, &mut steps2, &cancel, &tx, 0, "trip",
        &settled, &mut ctx2, &mut counts2,
    )
    .expect("same-device move lands before finish");
    assert!(!src2.exists(), "emptied source dir removed");
    let fin2 = durable::finish(2, &tx, &mut ctx2, held2.at(), counts2.merged);
    assert!(!fin2.ok && fin2.note == DIR_UNCONFIRMED, "source rmdir must never clear destination failure");
}
