// Paired tests for component-by-component held-folder resolution across small Replace trash, restore, and writes.
use super::{spelled, DestDir};
use crate::backend::collide::{CANCELLED, STILL_IN_TRASH, TRASH_REFUSED};
use crate::backend::copyfile::{copy_any, move_any, test_force_exdev, Progress};
use crate::backend::homerestore::restore_from_home;
use crate::backend::hometrash::{
    rename_to_home, set_test_trash_root, test_set_other_filesystem, trash_to_home,
};
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::testdir::TestDir;
use crate::backend::topdirtrash::{
    rename_to_replace_topdir, restore_from_topdir, test_set_mount_body, test_set_mount_options,
    Batch,
};
use crate::backend::trash;
use crate::backend::undo::Step;
use crate::error::FleaError;
use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const SYMLINK_RESTORE_REFUSED: &str =
    "a folder on the path is a symbolic link, so undo refused to restore there";

struct EnvGuard;
impl Drop for EnvGuard {
    fn drop(&mut self) {
        set_test_trash_root(None);
        test_set_other_filesystem(false);
        test_set_mount_body(None);
        test_set_mount_options(Some(Default::default()));
        test_force_exdev(false);
    }
}

struct Fixture {
    _guard: EnvGuard,
    root: TestDir,
    home_trash: PathBuf,
    top: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = TestDir::new(name);
        let home_trash = root.dir("home-trash");
        let top = root.dir("vol").canonicalize().unwrap();
        ["vol/dest/a/b", "vol/other/b", "src"].iter().for_each(|d| drop(root.dir(d)));
        set_test_trash_root(Some(home_trash.clone()));
        test_set_other_filesystem(false);
        test_set_mount_body(None);
        test_set_mount_options(Some(Default::default()));
        test_force_exdev(false);
        Self { _guard: EnvGuard, root, home_trash, top }
    }

    fn enable_local_topdir(&self) {
        test_set_other_filesystem(true);
        test_set_mount_body(Some(format!(
            "29 22 259:1 / {} rw - ext4 /dev/loop0 rw\n",
            self.top.display()
        )));
    }

    fn dest(&self) -> PathBuf { self.top.join("dest") }
    fn other(&self) -> PathBuf { self.top.join("other") }

    fn swap(&self) {
        std::fs::rename(self.dest().join("a"), self.dest().join("aside")).unwrap();
        symlink("../other", self.dest().join("a")).unwrap();
    }

    fn swap_back(&self) {
        std::fs::remove_file(self.dest().join("a")).unwrap();
        std::fs::rename(self.dest().join("aside"), self.dest().join("a")).unwrap();
    }

    fn home_trashed_count(&self) -> usize {
        std::fs::read_dir(self.home_trash.join("files")).map_or(0, Iterator::count)
    }

    fn topdir_trashed_count(&self) -> usize {
        let files = self.top.join(format!(
            ".Trash-{}/files",
            crate::backend::manifestdir::current_uid()
        ));
        std::fs::read_dir(files).map_or(0, Iterator::count)
    }
}

fn cancelled() -> FleaError {
    FleaError { where_: "transfer".into(), path: String::new(), msg: CANCELLED.into() }
}

fn run_transfer_op(src: &Path, dst: &Path, moving: bool, cross_device: bool) -> Result<(), FleaError> {
    test_force_exdev(cross_device);
    let cancel = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = Progress {
        cancel: &cancel, on_bytes: &mut sink, tree: None, partial: None,
        manifest: None, durability: None, for_move: moving, copied_entries: 0,
    };
    let result = if moving { move_any(src, dst, &mut p) } else { copy_any(src, dst, &mut p) };
    test_force_exdev(false);
    result
}

// Paired 1: small Replace via hometrash::rename_to_home refuses swapped intermediate symlink.
#[test]
fn small_replace_rename_to_home_refuses_swapped_subfolder() {
    let fx = Fixture::new("held-walk-rename-home");
    fx.root.file("vol/dest/a/b/first.txt", "first");
    fx.root.file("vol/dest/a/b/second.txt", "second");
    let theirs = fx.root.file("vol/other/b/second.txt", "other bytes");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let (mut unsynced, mut durable) = (BTreeSet::new(), None);

    rename_to_home(&held.at().join("a/b/first.txt"), &mut unsynced, &mut durable)
        .expect("first handled").expect("first trashed");
    fx.swap();
    let err = rename_to_home(&held.at().join("a/b/second.txt"), &mut unsynced, &mut durable)
        .expect("refused in-process").expect_err("must refuse swapped subfolder");
    assert_eq!(err, TRASH_REFUSED);
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "other bytes");
    assert_eq!(fx.home_trashed_count(), 1);

    fx.swap_back();
    rename_to_home(&held.at().join("a/b/second.txt"), &mut unsynced, &mut durable)
        .expect("second handled").expect("second trashed after swap_back");
    assert_eq!(fx.home_trashed_count(), 2);
}

// Paired 2: small Replace via topdirtrash::rename_to_replace_topdir refuses swapped intermediate symlink.
#[test]
fn small_replace_topdir_refuses_swapped_subfolder() {
    let fx = Fixture::new("held-walk-topdir");
    fx.enable_local_topdir();
    fx.root.file("vol/dest/a/b/first.txt", "first");
    fx.root.file("vol/dest/a/b/second.txt", "second");
    let theirs = fx.root.file("vol/other/b/second.txt", "other bytes");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let (mut batch, mut unsynced) = (Batch::read(), BTreeSet::new());

    rename_to_replace_topdir(&mut batch, &held.at().join("a/b/first.txt"), &mut unsynced)
        .expect("first handled").expect("first trashed");
    fx.swap();
    let err = rename_to_replace_topdir(&mut batch, &held.at().join("a/b/second.txt"), &mut unsynced)
        .expect("refused in-process").expect_err("must refuse swapped subfolder");
    assert_eq!(err, TRASH_REFUSED);
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "other bytes");
    assert_eq!(fx.topdir_trashed_count(), 1);

    fx.swap_back();
    rename_to_replace_topdir(&mut batch, &held.at().join("a/b/second.txt"), &mut unsynced)
        .expect("second handled").expect("second trashed after swap_back");
    assert_eq!(fx.topdir_trashed_count(), 2);
}

// Paired 3: small Replace via hometrash::trash_to_home (fallback path) refuses swapped intermediate symlink.
#[test]
fn small_replace_trash_to_home_refuses_swapped_subfolder() {
    let fx = Fixture::new("held-walk-trash-home");
    test_set_other_filesystem(true);
    fx.root.file("vol/dest/a/b/small.txt", "real small");
    let theirs = fx.root.file("vol/other/b/small.txt", "other small");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let cancel = AtomicBool::new(false);

    fx.swap();
    let err = trash_to_home(&held.at().join("a/b/small.txt"), &cancel)
        .expect_err("must refuse swapped subfolder");
    assert_eq!(err, TRASH_REFUSED);
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "other small");
    assert_eq!(fx.home_trashed_count(), 0);

    fx.swap_back();
    let entry = trash_to_home(&held.at().join("a/b/small.txt"), &cancel)
        .expect("succeeds once real folder is back");
    assert_eq!(spelled(&entry.original), fx.dest().join("a/b/small.txt"));
    assert_eq!(fx.home_trashed_count(), 1);
}

// Paired 4: put-back via homerestore::restore_from_home refuses swapped intermediate symlink and keeps Trash intact.
#[test]
fn small_replace_home_put_back_refuses_swapped_subfolder() {
    let fx = Fixture::new("held-walk-home-putback");
    let old = fx.root.file("vol/dest/a/b/small.txt", "original small");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let item = held.at().join("a/b/small.txt");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());

    let error = replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        fx.swap();
        Err(cancelled())
    }).unwrap_err();
    assert_eq!(error.msg, format!("{CANCELLED}{STILL_IN_TRASH} ({SYMLINK_RESTORE_REFUSED})"));
    assert_eq!(std::fs::read_dir(fx.other().join("b")).unwrap().count(), 0);
    assert_eq!(fx.home_trashed_count(), 1);
    let [Step::Trashed(entry)] = steps.as_slice() else { panic!("expected Trashed step: {steps:?}") };
    let direct = restore_from_home(entry).expect("handled").expect_err("refuses symlink");
    assert_eq!(direct.msg, SYMLINK_RESTORE_REFUSED);
    assert_eq!(std::fs::read_dir(fx.other().join("b")).unwrap().count(), 0);
    assert_eq!(fx.home_trashed_count(), 1);

    fx.swap_back();
    restore_from_home(entry).expect("handled").expect("restores cleanly");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "original small");
    assert_eq!(fx.home_trashed_count(), 0);
}

// Paired 4b: put-back via topdirtrash::restore_from_topdir refuses swapped intermediate symlink.
#[test]
fn small_replace_topdir_put_back_refuses_swapped_subfolder() {
    let fx = Fixture::new("held-walk-topdir-putback");
    fx.enable_local_topdir();
    let old = fx.root.file("vol/dest/a/b/small.txt", "topdir original");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let item = held.at().join("a/b/small.txt");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());

    let error = replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        fx.swap();
        Err(cancelled())
    }).unwrap_err();
    assert_eq!(error.msg, format!("{CANCELLED}{STILL_IN_TRASH} ({SYMLINK_RESTORE_REFUSED})"));
    assert_eq!(std::fs::read_dir(fx.other().join("b")).unwrap().count(), 0);
    assert_eq!(fx.topdir_trashed_count(), 1);
    let [Step::Trashed(entry)] = steps.as_slice() else { panic!("expected Trashed step: {steps:?}") };
    let direct = restore_from_topdir(entry).expect("handled").expect_err("refuses symlink");
    assert_eq!(direct, SYMLINK_RESTORE_REFUSED);
    assert_eq!(std::fs::read_dir(fx.other().join("b")).unwrap().count(), 0);

    fx.swap_back();
    restore_from_topdir(entry).expect("handled").expect("restores cleanly");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "topdir original");
    assert_eq!(fx.topdir_trashed_count(), 0);
}

fn assert_replacement_write_refuses_swapped_subfolder(label: &str, moving: bool, cross_device: bool) {
    let fx = Fixture::new(&format!("held-walk-write-{label}"));
    let old = fx.root.file("vol/dest/a/b/small.txt", "original bytes");
    let src = fx.root.file("src/small.txt", "replacement bytes");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let item = held.at().join("a/b/small.txt");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());

    let err = replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        fx.swap();
        run_transfer_op(&src, &item, moving, cross_device)
    }).unwrap_err();

    assert!(err.msg.contains(STILL_IN_TRASH), "{label}: expected STILL_IN_TRASH in {:?}", err.msg);
    assert!(!fx.other().join("b/small.txt").exists(), "{label}: link target untouched");
    assert_eq!(fx.home_trashed_count(), 1, "{label}: original stays in Trash");
    assert_eq!(std::fs::read_to_string(&src).unwrap(), "replacement bytes", "{label}: source intact");
    let [Step::Trashed(entry)] = steps.as_slice() else { panic!("{label}: expected Trashed step") };
    fx.swap_back();
    trash::restore(entry).unwrap_or_else(|e| panic!("{label}: restores after swap_back: {e:?}"));
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "original bytes");
    assert_eq!(fx.home_trashed_count(), 0);
}

// Paired 5a: Copy-Replace refuses swapped subfolder and keeps original in Trash.
#[test]
fn copy_replace_refuses_swapped_subfolder_and_keeps_original_in_trash() {
    assert_replacement_write_refuses_swapped_subfolder("copy", false, false);
}

// Paired 5b: Move-Replace (same-device) refuses swapped subfolder and keeps original in Trash.
#[test]
fn move_same_device_replace_refuses_swapped_subfolder_and_keeps_original_in_trash() {
    assert_replacement_write_refuses_swapped_subfolder("move-same-dev", true, false);
}

// Paired 5c: Move-Replace (cross-device) refuses swapped subfolder and keeps original in Trash.
#[test]
fn move_cross_device_replace_refuses_swapped_subfolder_and_keeps_original_in_trash() {
    assert_replacement_write_refuses_swapped_subfolder("move-cross-dev", true, true);
}

// Positive control 6a: valid nested small Replace via home Trash, local topdir Trash, and cross-device home Trash.
#[test]
fn valid_nested_small_replaces_succeed_and_undo_restores() {
    for (label, setup_mode) in [("home-same-dev", 0u8), ("local-topdir", 1u8), ("home-cross-dev", 2u8)] {
        let fx = Fixture::new(&format!("held-walk-ok-{label}"));
        if setup_mode == 1 {
            fx.enable_local_topdir();
        } else if setup_mode == 2 {
            test_set_other_filesystem(true);
        }
        let old = fx.root.file("vol/dest/a/b/small.txt", "before");
        let src = fx.root.file("src/small.txt", "after");
        let held = DestDir::recorded(&fx.dest()).unwrap();
        let item = held.at().join("a/b/small.txt");
        let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());

        replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
            run_transfer_op(&src, &item, false, false)
        }).unwrap_or_else(|e| panic!("{label} replace failed: {e:?}"));
        deferred.settle(&mut steps).expect("deferred settle");
        held.respell(&mut steps);
        drop(held);

        assert_eq!(std::fs::read_to_string(&old).unwrap(), "after", "{label}");
        let [Step::Trashed(entry)] = steps.as_slice() else { panic!("{label}: expected Trashed step") };
        assert_eq!(entry.original, old, "{label}: shown Entry.original");
        assert!(!entry.original.to_string_lossy().contains("/proc/self/fd/"), "{label}: no fd path");
        std::fs::remove_file(&old).unwrap();
        trash::restore(entry).unwrap_or_else(|e| panic!("{label} undo failed: {e:?}"));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "before", "{label}");
    }
}

// Positive control 6b: replacing a symbolic-link leaf inside real nested subfolders succeeds.
#[test]
fn replacing_symlink_leaf_inside_real_subfolders_succeeds() {
    let fx = Fixture::new("held-walk-leaf-link");
    let target = fx.root.file("vol/kept.txt", "kept target");
    let leaf = fx.dest().join("a/b/link");
    symlink("../../../kept.txt", &leaf).unwrap();
    let src = fx.root.file("src/new.txt", "new content");
    let held = DestDir::recorded(&fx.dest()).unwrap();
    let item = held.at().join("a/b/link");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());

    replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        run_transfer_op(&src, &item, false, false)
    }).expect("replacing symlink leaf inside real folders succeeds");
    deferred.settle(&mut steps).expect("deferred settle");
    held.respell(&mut steps);
    drop(held);

    assert_eq!(std::fs::read_to_string(&leaf).unwrap(), "new content");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept target");
    let [Step::Trashed(entry)] = steps.as_slice() else { panic!("expected Trashed step") };
    assert_eq!(entry.original, leaf);
    std::fs::remove_file(&leaf).unwrap();
    trash::restore(entry).expect("undo restores symlink leaf");
    assert_eq!(std::fs::read_link(&leaf).unwrap(), Path::new("../../../kept.txt"));
}
