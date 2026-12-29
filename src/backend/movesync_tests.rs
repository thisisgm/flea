// A source goes only once the drive holds its copy, on a fixed disk as on a stick (Loop 5, move durability).
use super::super::{move_any, test_force_exdev, Progress};
use super::sync_tree;
use crate::backend::durable::{self, Durability};
use crate::backend::testdir::TestDir;
use crate::error::FleaError;
use std::path::Path;
use std::sync::atomic::AtomicBool;

const EIO: i32 = 5;

fn moved(src: &Path, dst: &Path) -> Result<(), FleaError> {
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut durability = Durability::begin(dst.parent().unwrap());
    assert!(!durability.durable, "the sandbox stands for a fixed disk");
    let mut p = Progress {
        cancel: &flag,
        on_bytes: &mut sink,
        partial: None,
        tree: None,
        manifest: None,
        durability: Some(&mut durability),
        for_move: true,
        copied_entries: 0,
    };
    test_force_exdev(true);
    let outcome = move_any(src, dst, &mut p);
    test_force_exdev(false);
    outcome
}

#[test]
fn a_moved_file_and_its_folder_are_synced_before_the_source_goes() {
    durable::test_reset();
    let d = TestDir::new("movesync-file");
    let (src, out) = (d.file("f.txt", "body"), d.dir("out"));
    moved(&src, &out.join("f.txt")).expect("the move lands");
    let (files, dirs) = durable::test_counts();
    assert!(files >= 1, "the file's own bytes are synced");
    assert!(dirs >= 1, "and the folder naming it");
    assert!(!src.exists());
}

#[test]
fn a_file_the_disk_will_not_confirm_keeps_its_source() {
    durable::test_reset();
    let d = TestDir::new("movesync-fail");
    let (src, out) = (d.file("f.txt", "body"), d.dir("out"));
    durable::test_set_fail_files(true);
    let refused = moved(&src, &out.join("f.txt"));
    durable::test_reset();
    assert_eq!(
        refused.expect_err("no confirm").msg,
        durable::DIR_UNCONFIRMED
    );
    assert_eq!(std::fs::read_to_string(&src).unwrap(), "body");
}

#[test]
fn a_moved_folder_is_confirmed_by_one_sync_of_its_filesystem() {
    durable::test_reset();
    let d = TestDir::new("movesync-tree");
    let (tree, out) = (d.dir("tree"), d.dir("out"));
    for n in 0..20 {
        std::fs::write(tree.join(format!("{n}.txt")), "x").unwrap();
    }
    moved(&tree, &out.join("tree")).expect("the move lands");
    assert_eq!(
        durable::test_syncfs_count(),
        1,
        "one syncfs, not one sync a file"
    );
    assert!(!tree.exists());
    let again = d.dir("again");
    std::fs::write(again.join("a.txt"), "a").unwrap();
    durable::test_set_syncfs_errno(EIO);
    let refused = moved(&again, &out.join("again"));
    durable::test_reset();
    assert_eq!(
        refused.expect_err("no confirm").msg,
        durable::DIR_UNCONFIRMED
    );
    assert_eq!(std::fs::read_to_string(again.join("a.txt")).unwrap(), "a");
}

// A FUSE daemon never hears a syncfs, so each file and folder there is synced by itself, a link or fifo never opened.
#[test]
fn a_tree_is_synced_file_by_file_where_syncfs_means_nothing() {
    durable::test_reset();
    let d = TestDir::new("movesync-each");
    let tree = d.dir("tree");
    std::fs::create_dir(tree.join("sub")).unwrap();
    std::fs::write(tree.join("a.txt"), "a").unwrap();
    std::fs::write(tree.join("sub/b.txt"), "b").unwrap();
    std::os::unix::fs::symlink("/nowhere", tree.join("link")).unwrap();
    crate::backend::fifotest::mkfifo(&tree.join("pipe"));
    sync_tree(&tree).unwrap();
    assert_eq!(durable::test_counts().0, 4, "two files and two folders");
    durable::test_set_fail_files(true);
    let failed = sync_tree(&tree);
    durable::test_reset();
    failed.expect_err("one file that will not sync fails the tree");
}

// A copy that carries a mode shutting its owner out still confirms, through its filesystem.
#[test]
fn a_copy_its_owner_cannot_open_is_confirmed_through_its_filesystem() {
    use std::os::unix::fs::PermissionsExt;
    durable::test_reset();
    let d = TestDir::new("movesync-shut");
    let shut = d.file("shut.txt", "s");
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    sync_tree(&shut).expect("the filesystem answers for it");
    assert!(durable::test_syncfs_count() <= 1);
}

// A rename the filesystem refuses copies instead, and that copy is confirmed like any other move's.
#[test]
fn a_rename_that_copies_confirms_the_copy_before_the_source_goes() {
    use crate::backend::renamecompat::{
        rename_path, test_force_copy_fallback, test_force_fallback,
    };
    durable::test_reset();
    let d = TestDir::new("movesync-rename");
    let tree = d.dir("tree");
    std::fs::write(tree.join("a.txt"), "a").unwrap();
    test_force_copy_fallback(true);
    test_force_fallback(true);
    durable::test_set_syncfs_errno(EIO);
    let refused = rename_path(&tree, &d.join("other"));
    durable::test_reset();
    refused.expect_err("no confirm, so no rename");
    assert_eq!(std::fs::read_to_string(tree.join("a.txt")).unwrap(), "a");
    assert!(!d.join("other").exists(), "the unconfirmed copy went back");
    test_force_fallback(true);
    let renamed = rename_path(&tree, &d.join("other"));
    test_force_copy_fallback(false);
    renamed.expect("a confirmed copy lets the source go");
    assert_eq!(durable::test_syncfs_count(), 1);
    assert!(!tree.exists());
}
