// Paired Round 4 regression tests (part 1): mixed-fs FAT batch_syncfs, partial MergeDone, one-shot dir error, 70-deep restore order.
use super::DestDir;
use crate::backend::collide::{Ask, Question};
use crate::backend::copyfile::test_force_exdev;
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED};
use crate::backend::homerestore::{restore_from_home, SyncBatch};
use crate::backend::hometrash::{rename_to_home, set_test_trash_root, test_take_pinned_syncs};
use crate::backend::menu_actions::Selected;
use crate::backend::mergeapply::{self, Counts};
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;
use flea::bytename::ExactText as _;
use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;

#[path = "destwalk_r4_spill_tests.rs"]
mod spill_tests;

pub(super) struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        set_test_trash_root(None);
        test_force_exdev(false);
        durable::test_reset();
    }
}

pub(super) struct ModeGuard(pub(super) PathBuf);
impl Drop for ModeGuard {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

struct OtherFsDir {
    dir: PathBuf,
    files: Vec<PathBuf>,
}

impl OtherFsDir {
    fn new_different_dev(avoid_dev: u64, tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        for base in [Path::new("/dev/shm"), Path::new("/var/tmp")] {
            if let Ok(meta) = base.metadata()
                && meta.dev() != avoid_dev
            {
                let dir = base.join(format!("flea-r4-{tag}-{pid}-{n}"));
                if std::fs::create_dir(&dir).is_ok() {
                    return Self { dir, files: Vec::new() };
                }
            }
        }
        panic!("need a second writable filesystem with st_dev != {avoid_dev}");
    }

    fn create_file(&mut self, name: &str, body: &[u8]) -> std::fs::File {
        let path = self.dir.join(name);
        std::fs::write(&path, body).expect("write other-fs file");
        self.files.push(path.clone());
        std::fs::File::open(&path).expect("open other-fs file")
    }
}

impl Drop for OtherFsDir {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_dir(&self.dir);
    }
}

pub(super) fn merge_policy_full(
    src_top: &Path,
    held_dest: &Path,
    real_top: &Path,
    inner_mode: &str,
) -> crate::backend::collide::Policy {
    let mut seen = HashMap::new();
    seen.insert(src_top.to_path_buf(), ItemIdentity::inspect(real_top).unwrap());
    let outer = Question { id: 41, dest: held_dest.to_path_buf(), seen, twins: Default::default(), menu: None, fat: None };
    let paths = vec![src_top.to_string_lossy().into_owned()];
    let q = crate::backend::merge::combine(outer, crate::backend::merge::walk(&paths, held_dest, None));
    Ask { word: Some("merge".into()), id: 41, inner: Some(inner_mode.into()), fat: None }.policy(Some(q), held_dest)
}

// Paired R4-1: batch_syncfs held wave spanning two distinct filesystems confirms BOTH filesystems in BOTH orders.
#[test]
fn r4_mixed_fs_fat_batch_syncfs_confirms_both_filesystems_in_both_orders() {
    let _g = Guard;
    let d = TestDir::new("r4-mixed-fs-syncfs");
    let dest = d.dir("dest");
    let dev_a = dest.metadata().unwrap().dev();
    let mut other = OtherFsDir::new_different_dev(dev_a, "mixed");
    let dev_b = other.dir.metadata().unwrap().dev();
    assert_ne!(dev_a, dev_b);
    let path_a = d.file("dest/a.txt", "on-fs-a");
    durable::test_mark_durable(&dest);

    for (label, b_first) in [("A-then-B", false), ("B-then-A", true)] {
        durable::test_reset_counts();
        let mut dur = Durability::begin(&dest);
        dur.batch_syncfs = true;
        let fa = std::fs::File::open(&path_a).unwrap();
        let fb = other.create_file(if b_first { "b2.txt" } else { "b1.txt" }, b"on-fs-b");
        if b_first {
            dur.hold(fb, 7);
            dur.hold(fa, 7);
        } else {
            dur.hold(fa, 7);
            dur.hold(fb, 7);
        }
        dur.flush_dirs().expect("both filesystems confirm");
        assert_eq!(durable::test_syncfs_count(), 2, "{label}: must issue 1 syncfs per distinct destination filesystem");
    }
}

// Paired R4-2A: partial held merge through real MergeDone (1 landed sibling + 1 unreadable child, small FAT Copy)
// must settle held files (syncfs) and dirty pins while preserving failed=1 and durable=false.
#[test]
fn r4_partial_held_merge_through_merge_done_settles_dirty_pins_and_preserves_failure() {
    let _g = Guard;
    let d = TestDir::new("r4-partial-merge-done");
    let dest = d.dir("dest").canonicalize().unwrap();
    let trip_dst = d.dir("dest/trip").canonicalize().unwrap();
    let src_top = d.dir("src/trip");
    d.file("src/trip/a_good.txt", "landed sibling");
    let bad = d.file("src/trip/z_bad.txt", "cannot read");
    std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore_bad = ModeGuard(bad);

    durable::test_mark_durable(&dest);
    durable::test_set_fake_mountinfo(Some(&format!("29 22 8:1 / {} rw - vfat /dev/sda1 rw\n", dest.display())));
    let meta = dest.metadata().unwrap();
    let selected = Selected::opened(&dest.exact_text(), (meta.dev(), meta.ino()));
    let policy = merge_policy_full(&src_top, &dest, &trip_dst, "replace");
    let checks = TransferChecks { selection: None, destination: Some(selected), collision: policy };
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));

    run_transfer_checked(
        91, false, vec![src_top.exact_text().into_owned()], dest.clone(), cancel, tx, checks,
    );
    let done = rx
        .iter()
        .find_map(|msg| match msg {
            OpMsg::MergeDone { ok, failed, merged, durable, note, .. } => Some((ok, failed, merged, durable, note)),
            _ => None,
        })
        .expect("MergeDone sent");
    assert_eq!(done.0, 0, "top-level merge failed: {done:?}");
    assert_eq!(done.1, 1, "top-level failure count preserved: {done:?}");
    assert_eq!(done.2, 1, "good sibling counted as merged: {done:?}");
    assert!(!done.3, "partial failed merge must not report durable=true: {done:?}");
    assert_eq!(durable::test_syncfs_count(), 1, "small FAT Copy held file must syncfs even when ok+landed_partly==0");
    assert!(durable::test_counts().1 >= 1, "dirty pinned dir must fsync even when ok+landed_partly==0");
    assert_eq!(std::fs::read_to_string(dest.join("trip/a_good.txt")).unwrap(), "landed sibling");

    // Also verify a cancelled partial merge (1 landed small FAT sibling + cancel before next entry, landed == 0)
    // settles held files (syncfs) and dirty pins while preserving durable=false.
    durable::test_reset();
    let d_c = TestDir::new("r4-partial-merge-cancel");
    let dest_c = d_c.dir("dest").canonicalize().unwrap();
    let trip_c = d_c.dir("dest/trip").canonicalize().unwrap();
    let src_c1 = d_c.dir("src1/trip");
    d_c.file("src1/trip/a.txt", "landed before cancel");
    let src_c2 = d_c.dir("src2/trip");
    d_c.file("src2/trip/b.txt", "cancelled sibling");
    durable::test_mark_durable(&dest_c);
    durable::test_set_fake_mountinfo(Some(&format!("29 22 8:1 / {} rw - vfat /dev/sda1 rw\n", dest_c.display())));
    let held_c = DestDir::recorded(&dest_c).unwrap();
    let inner_c = merge_policy_full(&src_c1, held_c.at(), &trip_c, "replace").inner();
    let cancel_c = AtomicBool::new(false);
    let (tx_c, _rx_c) = channel();
    let settled_c = AtomicU64::new(0);
    let mut ctx_c = Durability::begin(&dest_c);
    let mut counts_c = Counts::default();
    let mut steps_c = Vec::new();
    mergeapply::merge_folder(
        93, &src_c1, &held_c.at().join("trip"), held_c.at(), false, &inner_c, &mut steps_c,
        &cancel_c, &tx_c, 0, "trip", &settled_c, &mut ctx_c, &mut counts_c,
    ).expect("first sibling lands");
    cancel_c.store(true, Ordering::Relaxed);
    let cancel_err = mergeapply::merge_folder(
        93, &src_c2, &held_c.at().join("trip"), held_c.at(), false, &inner_c, &mut steps_c,
        &cancel_c, &tx_c, 0, "trip", &settled_c, &mut ctx_c, &mut counts_c,
    ).expect_err("second sibling cancels");
    assert_eq!(cancel_err.msg, "cancelled");
    assert_eq!(durable::test_syncfs_count(), 0, "still held before finish");
    let fin_c = durable::finish(93, &tx_c, &mut ctx_c, held_c.at(), 0);
    assert!(!fin_c.ok && fin_c.note.is_empty(), "cancelled partial merge preserves durable=false");
    assert_eq!(durable::test_syncfs_count(), 1, "held FAT file must syncfs on cancelled partial merge");
    assert!(durable::test_counts().1 >= 1, "dirty pinned dir must fsync on cancelled partial merge");

    // Also verify file_failed with positive landed still settles remaining dirty directories.
    durable::test_reset();
    durable::test_mark_durable(&dest);
    let mut ctx = Durability::begin(&dest);
    ctx.batch_syncfs = false;
    ctx.touch(&dest);
    ctx.note_file_failed();
    let (tx2, _rx2) = channel();
    let fin = durable::finish(92, &tx2, &mut ctx, &dest, 1);
    assert!(!fin.ok && fin.note.is_empty(), "file_failed verdict preserved");
    assert_eq!(durable::test_counts().1, 1, "remaining dirty directories must still flush when file_failed=true");
}

// Paired R4-2B: one-shot directory I/O failure cleared before finish must NOT let finish report ok=true.
#[test]
fn r4_one_shot_dir_io_failure_persists_through_finish_after_fault_clears() {
    let _g = Guard;
    let d = TestDir::new("r4-oneshot-dir-fail");
    let dest = d.dir("dest");
    let child_dir = d.dir("dest/trip/child");
    let child_meta = child_dir.metadata().unwrap();
    let src_top = d.dir("src/trip");
    d.dir("src/trip/child");
    d.file("src/trip/child/c.txt", "child bytes");
    d.file("src/trip/p.txt", "parent bytes");
    durable::test_mark_durable(&dest);
    durable::test_set_fail_dir_id(Some((child_meta.dev(), child_meta.ino())));
    test_force_exdev(true);

    let held = DestDir::recorded(&dest).unwrap();
    let dst_top = held.at().join("trip");
    let inner = merge_policy_full(&src_top, held.at(), &dest.join("trip"), "replace").inner();
    let cancel = AtomicBool::new(false);
    let (tx, _rx) = channel();
    let settled = AtomicU64::new(0);
    let mut ctx = Durability::begin(&dest);
    let mut counts = Counts::default();
    let mut steps = Vec::new();

    let _ = mergeapply::merge_folder(
        1, &src_top, &dst_top, held.at(), true, &inner, &mut steps, &cancel, &tx, 0, "trip",
        &settled, &mut ctx, &mut counts,
    )
    .expect_err("failed child fsync fails the batch");
    // Clear the fault BEFORE final finish with another landed item!
    durable::test_set_fail_dir_id(None);
    let fin = durable::finish(1, &tx, &mut ctx, held.at(), 1);
    assert!(!fin.ok && fin.note == DIR_UNCONFIRMED, "one-shot pinned dir error must persist through finish: {:?}", (fin.ok, fin.note));

    // Also verify one-shot path-based touch error persists after fault clears.
    durable::test_reset_counts();
    let mut ctx2 = Durability::begin(&dest);
    ctx2.touch(&dest);
    durable::test_set_fail_dirs(true);
    assert!(ctx2.flush_dirs().is_err());
    durable::test_set_fail_dirs(false);
    let fin2 = durable::finish(2, &tx, &mut ctx2, &dest, 1);
    assert!(!fin2.ok && fin2.note == DIR_UNCONFIRMED, "one-shot path dir error must persist through finish");
}

// Paired R4-3A: restoring below 70 missing folders syncs strictly deepest-first across the spill boundary,
// and separate restores visiting an existing child before its parent still sync child before parent.
#[test]
fn r4_homerestore_70_missing_folders_and_child_before_parent_sync_deepest_first() {
    let _g = Guard;
    let d = TestDir::new("r4-restore-70-deep");
    let home_trash = d.dir("home-trash");
    set_test_trash_root(Some(home_trash));
    let dest = d.dir("dest");
    let mut rel = PathBuf::new();
    for i in 1..=70 {
        rel.push(format!("d{i:02}"));
    }
    std::fs::create_dir_all(dest.join(&rel)).unwrap();
    let file_rel = rel.join("leaf.txt");
    std::fs::write(dest.join(&file_rel), "deep payload").unwrap();
    let held = DestDir::recorded(&dest).unwrap();
    let (mut unsynced, mut durable_flag) = (BTreeSet::new(), None);
    let entry = rename_to_home(&held.at().join(&file_rel), &mut unsynced, &mut durable_flag)
        .expect("handled")
        .expect("trashed");
    for i in (1..=70).rev() {
        let mut p = dest.clone();
        for j in 1..=i {
            p.push(format!("d{j:02}"));
        }
        std::fs::remove_dir(&p).unwrap();
    }

    let _ = test_take_pinned_syncs();
    let baseline = durable::test_open_under(&dest);
    let batch = SyncBatch::open();
    restore_from_home(&entry).expect("handled").expect("restored 70 levels deep");
    let after_restore = durable::test_open_under(&dest).saturating_sub(baseline);
    assert!(after_restore <= 64, "open dir fds after restore exceeded 64: {after_restore}");
    let _ = batch.close();
    assert_eq!(durable::test_open_under(&dest), baseline, "all fds closed after batch");

    let mut expected_order = Vec::with_capacity(71);
    for i in (1..=70).rev() {
        let mut p = dest.clone();
        for j in 1..=i {
            p.push(format!("d{j:02}"));
        }
        let m = p.metadata().unwrap();
        expected_order.push((m.dev(), m.ino()));
    }
    let root_m = dest.metadata().unwrap();
    expected_order.push((root_m.dev(), root_m.ino()));
    let synced = test_take_pinned_syncs();
    assert_eq!(synced, expected_order, "70-folder restore must sync strictly deepest-first across spill boundary");

    // Separate restores visiting existing child a/b/c BEFORE parent a/b must still sync child before parent.
    let ab = d.dir("dest/a/b");
    let abc = d.dir("dest/a/b/c");
    let ab_id = (ab.metadata().unwrap().dev(), ab.metadata().unwrap().ino());
    let abc_id = (abc.metadata().unwrap().dev(), abc.metadata().unwrap().ino());
    d.file("dest/a/b/c/child.txt", "c");
    d.file("dest/a/b/parent.txt", "p");
    let e_child = rename_to_home(&held.at().join("a/b/c/child.txt"), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    let e_parent = rename_to_home(&held.at().join("a/b/parent.txt"), &mut unsynced, &mut durable_flag).unwrap().unwrap();
    let _ = test_take_pinned_syncs();
    let batch = SyncBatch::open();
    restore_from_home(&e_child).unwrap().unwrap();
    restore_from_home(&e_parent).unwrap().unwrap();
    let _ = batch.close();
    let synced = test_take_pinned_syncs();
    let child_pos = synced.iter().position(|id| *id == abc_id).expect("child synced");
    let parent_pos = synced.iter().position(|id| *id == ab_id).expect("parent synced");
    assert!(child_pos < parent_pos, "child must sync before parent regardless of insertion order: {synced:?}");
}
