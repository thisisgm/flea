// Regression tests for flat held-path zero-alloc/zero-lookup fast returns, linear merge walks, and pinned-fd syncs.
use super::{
    resolve_held_dir, resolve_held_existing, resolve_held_or_create_parent_tracking,
    test_take_lookups, test_take_walks, DestDir, HeldTarget, WalkError,
};
use crate::backend::collide::{Ask, Question};
use crate::backend::copyfile::{
    copy_any, move_any, move_cross_device_checked, test_before_confirm, test_force_exdev, Progress,
};
use crate::backend::durable::{self, Durability};
use crate::backend::homerestore::{restore_from_home, SyncBatch};
use crate::backend::hometrash::{
    rename_to_home, set_test_trash_root, sync_dir, test_set_other_filesystem,
    test_take_pinned_syncs,
};
use crate::backend::mergeapply::{self, replacing_deferred, Counts, Deferred};
use crate::backend::searchprior::alloc_tests::count_allocations;
use crate::backend::testdir::TestDir;
use crate::backend::topdirtrash::{
    rename_to_replace_topdir, test_set_mount_body, test_set_mount_options, Batch,
};
use crate::backend::undo::ItemIdentity;
use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::{symlink, MetadataExt};
use std::path::PathBuf;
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

fn progress<'a>(
    cancel: &'a AtomicBool,
    sink: &'a mut dyn FnMut(u64, u64),
    durability: Option<&'a mut Durability>,
    for_move: bool,
) -> Progress<'a> {
    Progress {
        cancel,
        on_bytes: sink,
        tree: None,
        partial: None,
        manifest: None,
        durability,
        for_move,
        copied_entries: 0,
    }
}

// Blocker 1: flat held paths (/proc/self/fd/N/leaf) take zero HELD lookups and zero walker allocations,
// while non-normal forms are still refused and nested held paths still walk with O_NOFOLLOW | O_DIRECTORY.
#[test]
fn flat_held_paths_take_zero_lookups_and_zero_walker_allocations() {
    let _g = Guard;
    let d = TestDir::new("held-flat-fastpath");
    let trash = d.dir("trash");
    set_test_trash_root(Some(trash));
    let dest = d.dir("dest");
    d.dir("dest/a");
    let held = DestDir::recorded(&dest).unwrap();
    let flat_leaf = held.at().join("leaf.txt");
    let nested_leaf = held.at().join("a/leaf.txt");
    let unheld = dest.join("a/leaf.txt");

    // Direct resolver checks: 0 allocations and 0 HELD lookups on flat leaf, bare root, and unheld path.
    let _ = (test_take_lookups(), test_take_walks());
    let (res, allocs) = count_allocations(|| resolve_held_existing(&flat_leaf));
    assert!(matches!(res, Ok(HeldTarget::Direct(p)) if p == flat_leaf));
    assert_eq!(allocs, 0, "flat held resolve_held_existing must not allocate");
    assert_eq!(test_take_lookups(), 0, "flat held resolve_held_existing must not lock HELD");
    assert_eq!(test_take_walks(), 0, "flat held resolve_held_existing must not walk");

    let (res, allocs) = count_allocations(|| resolve_held_dir(held.at()));
    assert!(matches!(res, Ok(HeldTarget::Direct(p)) if p == held.at()));
    assert_eq!(allocs, 0, "bare held root resolve_held_dir must not allocate");
    assert_eq!(test_take_lookups(), 0, "bare held root resolve_held_dir must not lock HELD");
    assert_eq!(test_take_walks(), 0);

    let (res, allocs) = count_allocations(|| resolve_held_or_create_parent_tracking(&flat_leaf, None));
    assert!(matches!(res, Ok(HeldTarget::Direct(p)) if p == flat_leaf));
    assert_eq!(allocs, 0, "flat held resolve_held_or_create_parent must not allocate");
    assert_eq!(test_take_lookups(), 0, "flat held resolve_held_or_create_parent must not lock HELD");

    let (res, allocs) = count_allocations(|| resolve_held_existing(&unheld));
    assert!(matches!(res, Ok(HeldTarget::Direct(p)) if p == unheld));
    assert_eq!(allocs, 0, "unheld path must not allocate");
    assert_eq!(test_take_lookups(), 0);

    // Non-normal forms remain validated and refused.
    assert!(matches!(resolve_held_existing(&held.at().join(".")), Err(WalkError::Symlink)));
    assert!(matches!(resolve_held_existing(&held.at().join("..")), Err(WalkError::Symlink)));
    assert!(matches!(resolve_held_existing(&held.at().join("a/../leaf.txt")), Err(WalkError::Symlink)));
    assert!(matches!(resolve_held_existing(held.at()), Err(WalkError::Io(_))));

    // Flat held Copy and Move (no Replace): 0 HELD lookups and 0 walks.
    let src_copy = d.file("src_copy.txt", "copy data");
    let src_move = d.file("src_move.txt", "move data");
    let src_xdev = d.file("src_xdev.txt", "xdev data");
    let cancel = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let _ = (test_take_lookups(), test_take_walks());
    copy_any(&src_copy, &held.at().join("c.txt"), &mut progress(&cancel, &mut sink, None, false)).unwrap();
    move_any(&src_move, &held.at().join("m.txt"), &mut progress(&cancel, &mut sink, None, true)).unwrap();
    test_force_exdev(true);
    move_any(&src_xdev, &held.at().join("x.txt"), &mut progress(&cancel, &mut sink, None, true)).unwrap();
    test_force_exdev(false);
    assert_eq!(test_take_lookups(), 0, "flat held Copy/Move must do 0 HELD registry lookups");
    assert_eq!(test_take_walks(), 0, "flat held Copy/Move must do 0 walker opens");

    // Flat held Replace (Deferred::spelled + replacing_deferred + Copy/Move): 0 walker lookups and 0 walker opens.
    let src_rep = d.file("src_rep.txt", "replacement");
    let src_rep_mv = d.file("src_rep_mv.txt", "replacement move");
    let mut steps = Vec::new();
    let mut deferred = Deferred::begin();
    let _ = (test_take_lookups(), test_take_walks());
    replacing_deferred(&held.at().join("c.txt"), &mut steps, &mut deferred, &cancel, |_| {
        copy_any(&src_rep, &held.at().join("c.txt"), &mut progress(&cancel, &mut sink, None, false))
    }).unwrap();
    replacing_deferred(&held.at().join("m.txt"), &mut steps, &mut deferred, &cancel, |_| {
        move_any(&src_rep_mv, &held.at().join("m.txt"), &mut progress(&cancel, &mut sink, None, true))
    }).unwrap();
    assert_eq!(test_take_lookups(), 0, "flat held Replace Copy/Move must do 0 walker HELD lookups");
    assert_eq!(test_take_walks(), 0, "flat held Replace Copy/Move must do 0 walker opens");

    // Nested held path still performs the full O_NOFOLLOW | O_DIRECTORY walk.
    let _ = (test_take_lookups(), test_take_walks());
    let pinned = resolve_held_existing(&nested_leaf).unwrap();
    assert!(pinned.is_pinned(), "nested held path must pin its parent fd");
    assert_eq!(test_take_lookups(), 1);
    assert_eq!(test_take_walks(), 1);
}

// Blocker 1b: deep merge_dir chain under a held folder walks O(depth), not O(depth^2).
#[test]
fn deep_held_merge_reuses_pinned_parent_linearly() {
    let _g = Guard;
    let d = TestDir::new("held-merge-linear");
    let dest = d.dir("dest");
    d.dir("dest/trip/d1/d2/d3/d4/d5");
    d.dir("src/trip/d1/d2/d3/d4/d5");
    d.file("src/trip/d1/d2/d3/d4/d5/f1.txt", "one");
    d.file("src/trip/d1/d2/d3/d4/d5/f2.txt", "two");
    let held = DestDir::recorded(&dest).unwrap();
    let src_top = d.join("src/trip");
    let dst_top = held.at().join("trip");
    let mut seen = HashMap::new();
    seen.insert(src_top.clone(), ItemIdentity::inspect(&dest.join("trip")).unwrap());
    let outer = Question { id: 7, dest: held.at().to_path_buf(), seen, twins: Default::default(), menu: None, fat: None };
    let paths = vec![src_top.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, held.at(), None));
    let inner = Ask { word: Some("merge".into()), id: 7, inner: Some("replace".into()), fat: None }
        .policy(Some(q), held.at())
        .inner();
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(held.at());
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    let _ = test_take_walks();
    mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    ).unwrap();
    let walks = test_take_walks();
    // Depth 6 ("trip" + d1..d5): linear reuse does 6 opens (1 per level) vs quadratic 21+ with per-file re-walks.
    assert!(walks <= 8, "expected linear O(depth) walks for depth-6 merge, got {walks}");
    assert_eq!(counts.merged, 2);
    assert_eq!(std::fs::read_to_string(dest.join("trip/d1/d2/d3/d4/d5/f1.txt")).unwrap(), "one");
    assert_eq!(std::fs::read_to_string(dest.join("trip/d1/d2/d3/d4/d5/f2.txt")).unwrap(), "two");
}

// Blocker 2a: hometrash and topdirtrash renames sync the pinned parent fd directly, never queueing
// a multi-component held path in unsynced, and sync_dir refuses a swapped intermediate symlink.
#[test]
fn trash_renames_sync_pinned_parent_fd_and_sync_dir_refuses_symlink_swap() {
    let _g = Guard;
    let d = TestDir::new("held-pinned-trash-sync");
    let home_trash = d.dir("home-trash");
    let top = d.dir("vol").canonicalize().unwrap();
    for sub in ["vol/dest/a/b", "vol/other/b"] {
        d.dir(sub);
    }
    set_test_trash_root(Some(home_trash));
    let real_b = top.join("dest/a/b");
    let real_b_id = {
        let m = real_b.metadata().unwrap();
        (m.dev(), m.ino())
    };
    let held = DestDir::recorded(&top.join("dest")).unwrap();

    // Home Trash rename: pinned parent synced directly, unsynced holds only files + info.
    d.file("vol/dest/a/b/home.txt", "home bytes");
    let (mut unsynced, mut durable) = (BTreeSet::new(), None);
    let _ = test_take_pinned_syncs();
    rename_to_home(&held.at().join("a/b/home.txt"), &mut unsynced, &mut durable)
        .expect("handled").expect("trashed");
    assert!(test_take_pinned_syncs().contains(&real_b_id), "pinned parent inode must be synced directly");
    assert!(!unsynced.contains(&held.at().join("a/b")), "multi-component held parent must not enter unsynced");

    // Local topdir Trash rename: pinned parent synced directly, unsynced holds only files + info.
    test_set_other_filesystem(true);
    test_set_mount_body(Some(format!("29 22 259:1 / {} rw - ext4 /dev/loop0 rw\n", top.display())));
    d.file("vol/dest/a/b/top.txt", "topdir bytes");
    let (mut batch, mut unsynced) = (Batch::read(), BTreeSet::new());
    let _ = test_take_pinned_syncs();
    rename_to_replace_topdir(&mut batch, &held.at().join("a/b/top.txt"), &mut unsynced)
        .expect("handled").expect("trashed");
    assert!(test_take_pinned_syncs().contains(&real_b_id), "topdir pinned parent inode must be synced directly");
    assert!(!unsynced.contains(&held.at().join("a/b")), "topdir multi-component held parent must not enter unsynced");

    // Swapping intermediate "a" to a symlink causes direct sync_dir and durable::fsync_dir to refuse with ELOOP.
    std::fs::rename(top.join("dest/a"), top.join("dest/aside")).unwrap();
    symlink("../other", top.join("dest/a")).unwrap();
    let err = sync_dir(&held.at().join("a/b")).unwrap_err();
    assert_eq!(err.raw_os_error(), Some(libc::ELOOP), "sync_dir must refuse swapped intermediate symlink");
    let err = durable::fsync_dir(&held.at().join("a/b")).unwrap_err();
    assert_eq!(err.raw_os_error(), Some(libc::ELOOP), "fsync_dir must refuse swapped intermediate symlink");
}

// Blocker 2b: homerestore SyncBatch keeps the pinned parent fd so a symlink swap before SyncBatch::close
// still syncs the real restored parent inode and never follows the link.
#[test]
fn homerestore_sync_batch_syncs_pinned_parent_after_symlink_swap() {
    let _g = Guard;
    let d = TestDir::new("held-pinned-restore-sync");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    d.dir("dest/a/b");
    d.dir("other/b");
    let real_b_id = {
        let m = dest.join("a/b").metadata().unwrap();
        (m.dev(), m.ino())
    };
    let other_b_id = {
        let m = d.join("other/b").metadata().unwrap();
        (m.dev(), m.ino())
    };
    d.file("dest/a/b/item.txt", "restored");
    let held = DestDir::recorded(&dest).unwrap();
    let item = held.at().join("a/b/item.txt");
    let (mut unsynced, mut durable) = (BTreeSet::new(), None);
    let entry = rename_to_home(&item, &mut unsynced, &mut durable).unwrap().unwrap();

    let _ = test_take_pinned_syncs();
    let batch = SyncBatch::open();
    restore_from_home(&entry).expect("handled").expect("restored");
    // Swap "a" to a symlink BEFORE SyncBatch closes and syncs!
    std::fs::rename(dest.join("a"), dest.join("aside")).unwrap();
    symlink("../other", dest.join("a")).unwrap();
    batch.close().expect("sync batch close");

    let synced = test_take_pinned_syncs();
    assert!(synced.contains(&real_b_id), "SyncBatch must sync the real pinned parent inode");
    assert!(!synced.contains(&other_b_id), "SyncBatch must never sync the symlink target");
    assert_eq!(std::fs::read_to_string(dest.join("aside/b/item.txt")).unwrap(), "restored");
}

// Blocker 2c: cross-device move confirm_dest uses the pinned parent fd even when an intermediate
// folder is swapped to a symlink between copy_seen_at and confirm_dest (both non-durable and durable).
#[test]
fn cross_device_move_confirm_dest_stays_pinned_across_mid_move_symlink_swap() {
    for (label, force_durable) in [("fixed", false), ("durable", true)] {
        let _g = Guard;
        durable::test_reset();
        let d = TestDir::new(&format!("held-pinned-confirm-{label}"));
        let dest = d.dir("dest");
        d.dir("dest/a/b");
        d.dir("other/b");
        // Plant a decoy file at the symlink target so an unpinned confirm_dest would follow it!
        d.file("other/b/file.txt", "decoy");
        let src = d.file("src.txt", "real move bytes");
        if force_durable {
            durable::test_mark_durable(&dest);
        }
        let held = DestDir::recorded(&dest).unwrap();
        let dst = held.at().join("a/b/file.txt");
        let dest_swap = dest.clone();
        test_before_confirm(move |_| {
            std::fs::rename(dest_swap.join("a"), dest_swap.join("aside")).unwrap();
            symlink("../other", dest_swap.join("a")).unwrap();
        });
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        let mut dur = Durability::begin(&dest);
        let mut p = progress(&cancel, &mut sink, Some(&mut dur), true);
        let result = move_cross_device_checked(&src, &dst, &mut p);
        assert!(result.is_ok(), "{label}: pinned confirm_dest must succeed on real parent: {:?}", result.err().map(|e| e.error));
        assert!(!src.exists(), "{label}: source removed after pinned confirm");
        assert_eq!(std::fs::read_to_string(dest.join("aside/b/file.txt")).unwrap(), "real move bytes");
        assert_eq!(std::fs::read_to_string(d.join("other/b/file.txt")).unwrap(), "decoy");
        let (_, dir_flushes) = durable::test_counts();
        assert!(dir_flushes >= 1, "{label}: pinned parent directory must be fsynced");
        // Finishing durability after pinned drops must not fail on stale fd paths.
        let (tx, _rx) = channel();
        let fin = durable::finish(1, &tx, &mut dur, held.at(), 1);
        assert!(fin.note.is_empty(), "{label}: finish must not report stale dir error: {:?}", fin.note);
        // After swap, attempting to fsync the multi-component held path refuses with ELOOP.
        assert_eq!(durable::fsync_dir(&held.at().join("a/b")).unwrap_err().raw_os_error(), Some(libc::ELOOP));
        let _ = PathBuf::from(&dst);
    }
}

// Round 3 extra: readable 0o700 trip/child with simulated per-inode fsync I/O failure on child while trip succeeds
// must NOT let trip's sync erase child's failure; staged move fails with DIR_UNCONFIRMED and preserves source.
#[test]
fn held_merge_exdev_move_per_inode_child_fsync_error_preserves_source() {
    let _g = Guard;
    let d = TestDir::new("held-merge-per-inode-fail");
    let dest = d.dir("dest");
    let child_dir = d.dir("dest/trip/child");
    let child_meta = child_dir.metadata().unwrap();
    let src_top = d.dir("src/trip");
    d.dir("src/trip/child");
    let src_child = d.file("src/trip/child/c.txt", "child bytes");
    let src_parent = d.file("src/trip/p.txt", "parent bytes");
    durable::test_mark_durable(&dest);
    durable::test_set_fail_dir_id(Some((child_meta.dev(), child_meta.ino())));
    test_force_exdev(true);

    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let mut seen = HashMap::new();
    seen.insert(src_top.clone(), ItemIdentity::inspect(&dest.join("trip")).unwrap());
    let outer = Question { id: 23, dest: held.at().to_path_buf(), seen, twins: Default::default(), menu: None, fat: None };
    let paths = vec![src_top.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, held.at(), None));
    let inner = Ask { word: Some("merge".into()), id: 23, inner: Some("replace".into()), fat: None }
        .policy(Some(q), held.at())
        .inner();
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    let err = mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect_err("failed child fsync must fail the staged batch");
    assert!(err.msg.contains(durable::DIR_UNCONFIRMED), "got: {}", err.msg);
    assert_eq!(std::fs::read_to_string(&src_child).unwrap(), "child bytes", "child source must stay intact");
    assert_eq!(std::fs::read_to_string(&src_parent).unwrap(), "parent bytes", "batch source must stay intact");
    let fin = durable::finish(1, &tx, &mut ctx, held.at(), 1);
    assert!(!fin.ok && fin.note == durable::DIR_UNCONFIRMED, "final finish must still report DIR_UNCONFIRMED");
}
