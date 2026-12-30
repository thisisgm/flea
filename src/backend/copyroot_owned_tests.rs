// What another program puts in a copied folder stays, whatever happens to the copy around it.
use super::tests::{theirs_in, transfer, Drives};
use crate::backend::collide::{tests::owned, Policy};
use crate::backend::copyfile::{test_after_link, test_before_folder_open};
use crate::backend::copymanifest::test_room;
use crate::backend::copystage::{test_in_place, test_leaf_for};
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, Journal};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::channel, Arc};

fn undo(entry: Entry) -> Result<String, String> {
    let mut journal = Journal::new();
    if !entry.steps.is_empty() {
        journal.push(entry);
    }
    journal.undo().map_err(|e| e.msg)
}

fn names(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    found.sort();
    found
}

// The other program's file has the name of a source file, so the copy cannot make its own and fails with nothing of it there.
#[test]
fn a_failed_copy_keeps_a_file_that_took_a_name_before_it() {
    for moving in [false, true] {
        let d = TestDir::new("ownedstaged");
        let source = d.dir("source/item");
        fs::write(source.join("a"), "a").unwrap();
        let _drives = Drives::apart();
        test_before_folder_open(|at| fs::write(at.join("a"), "theirs").unwrap());
        let (ok, entry) = transfer(&d, moving, &source, &Arc::new(AtomicBool::new(false)));
        assert_eq!((ok, theirs_in(&d.join("dest"))), (0, vec!["a".to_string()]), "moving {moving}");
        let undone = undo(entry);
        assert_eq!(theirs_in(&d.join("dest")), ["a"], "moving {moving}: {undone:?}");
        assert_eq!(fs::read_to_string(source.join("a")).unwrap(), "a");
    }
}

// The records of the copy are whole, and the folder is cancelled as soon as another program has put its file there.
#[test]
fn a_cancel_keeps_a_file_put_in_a_recorded_copy() {
    for (in_place, moving) in [(true, false), (true, true), (false, false), (false, true)] {
        let d = TestDir::new("ownedcancel");
        let source = d.dir("source/item");
        fs::write(source.join("a"), "a").unwrap();
        let _drives = Drives::apart();
        test_in_place(in_place);
        let cancel = Arc::new(AtomicBool::new(false));
        let late = Arc::clone(&cancel);
        test_before_folder_open(move |at| {
            fs::write(at.join("added"), "theirs").unwrap();
            late.store(true, Ordering::Release);
        });
        let (ok, entry) = transfer(&d, moving, &source, &cancel);
        let what = format!("in place {in_place}, moving {moving}");
        assert_eq!((ok, theirs_in(&d.join("dest"))), (0, vec!["added".to_string()]), "{what}");
        let undone = undo(entry);
        assert_eq!(theirs_in(&d.join("dest")), ["added"], "{what}: {undone:?}");
    }
}

// Undo copies a moved folder back from another drive that takes no link, so the move back is refused after some of it landed.
#[test]
fn a_refused_undo_of_a_move_keeps_a_file_put_in_its_copy() {
    use crate::backend::renamecompat::test_fail_renameat2;
    for in_place in [true, false] {
        let d = TestDir::new("ownedback");
        let (source, landed) = (d.dir("source/item"), d.join("dest/item"));
        fs::write(source.join("a"), "a").unwrap();
        std::os::unix::fs::symlink("a", source.join("link")).unwrap();
        let mut journal = Journal::new();
        journal.push(transfer(&d, true, &source, &Arc::new(AtomicBool::new(false))).1);
        assert!(landed.is_dir() && !source.exists());
        let _drives = Drives::apart();
        test_in_place(in_place);
        crate::backend::unheld::test_force_linkless(true);
        test_fail_renameat2(libc::EXDEV);
        test_before_folder_open(|at| fs::write(at.join("added"), "theirs").unwrap());
        let refused = journal.undo();
        assert_eq!(theirs_in(&d.join("source")), ["added"], "in place {in_place}: {refused:?}");
        assert!(refused.is_err() && landed.join("link").is_symlink() && landed.join("a").exists(), "in place {in_place}");
    }
}

// The whole folder is copied with no room for its records, and another program's file is in it before the folder is finished.
// Without creation records, the folder is never eligible for deletion.
#[test]
fn undo_keeps_a_file_put_in_a_whole_copy_without_records() {
    for redone in [false, true] {
        let d = TestDir::new("ownedcount");
        let source = d.dir("source/item");
        fs::write(source.join("a"), "a").unwrap();
        let _drives = Drives::apart();
        let (cancel, mut journal) = (Arc::new(AtomicBool::new(false)), Journal::new());
        if redone {
            journal.push(transfer(&d, false, &source, &cancel).1);
            journal.undo().unwrap();
        }
        test_in_place(true);
        test_room(Some(0));
        test_before_folder_open(|at| fs::write(at.join("added"), "theirs").unwrap());
        if redone {
            journal.redo(1, &cancel, &channel().0).unwrap();
            assert_eq!(journal.len(), 1);
        } else {
            let (ok, entry) = transfer(&d, false, &source, &cancel);
            assert_eq!(ok, 1);
            journal.push(entry);
        }
        let refused = journal.undo();
        assert_eq!(theirs_in(&d.join("dest")), ["added"], "redone {redone}: {refused:?}");
        assert!(refused.is_err() && d.join("dest/item/a").exists(), "redone {redone}: {refused:?}");
    }
}

// Even an unchanged folder has no safe Undo when the creation records are unavailable.
#[test]
fn undo_refuses_a_whole_copy_without_records() {
    for in_place in [false, true] {
        let d = TestDir::new("ownedwhole");
        let source = d.dir("source/item");
        fs::create_dir_all(source.join("nested/empty")).unwrap();
        fs::write(source.join("nested/a"), "a").unwrap();
        std::os::unix::fs::symlink("a", source.join("nested/link")).unwrap();
        let _drives = Drives::apart();
        test_in_place(in_place);
        test_room(Some(0));
        let (ok, entry) = transfer(&d, false, &source, &Arc::new(AtomicBool::new(false)));
        assert_eq!(ok, 1);
        assert!(undo(entry).unwrap_err().contains("could not be read"), "in place {in_place}");
        assert_eq!(names(&d.join("dest")), ["item"]);
    }
}

// A process that no longer runs.
fn dead_pid() -> u32 {
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

// Why the copy of one item failed.
fn refused(source: &Path, dest: &Path, cancel: &Arc<AtomicBool>) -> String {
    let (tx, rx) = channel();
    let checks = TransferChecks { selection: None, destination: None, collision: Policy::default() };
    run_transfer_listed(1, false, owned(&[source]), dest.to_path_buf(), Arc::clone(cancel), tx, checks, None);
    rx.iter().find_map(|msg| if let OpMsg::Item { ok: false, err, .. } = msg { Some(err) } else { None }).expect("a refused item")
}

// Another program's file is in a hidden folder that could not get the name that keeps it, and Flea ends. The next copy to the
// same place finds the leftover of a process that is gone, and leaves it all the same.
#[test]
fn the_next_copy_keeps_a_file_in_a_leftover_that_could_not_be_renamed() {
    let d = TestDir::new("ownedsweep");
    let (source, dest) = (d.dir("source/item"), d.dir("dest"));
    std::os::unix::fs::symlink("nowhere", source.join("link")).unwrap();
    let closed = dest.clone();
    test_after_link(move |at| {
        fs::remove_file(at).unwrap();
        fs::write(at, "theirs").unwrap();
        fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap();
    });
    let said = refused(&source, &dest, &Arc::new(AtomicBool::new(false)));
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
    let [left] = &names(&dest)[..] else { panic!("one leftover") };
    assert!(!left.ends_with("-kept"), "{left}");
    // What the leftover is called once this process is gone.
    fs::rename(dest.join(left), dest.join(test_leaf_for(dead_pid(), 1))).unwrap();
    let other = d.file("source/other", "other");
    assert_eq!(transfer(&d, false, &other, &Arc::new(AtomicBool::new(false))).0, 1);
    assert_eq!(theirs_in(&dest), ["link"], "{said}");
}

// The name that keeps a leftover is taken, more than once, and the leftover gets another one that no sweep takes.
#[test]
fn a_leftover_whose_kept_name_is_taken_gets_another() {
    let d = TestDir::new("ownedtaken");
    let (source, dest) = (d.dir("source/item"), d.dir("dest"));
    std::os::unix::fs::symlink("nowhere", source.join("link")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let late = Arc::clone(&cancel);
    test_after_link(move |at| {
        late.store(true, Ordering::Release);
        fs::remove_file(at).unwrap();
        fs::write(at, "theirs").unwrap();
        let hidden = fs::canonicalize(at.parent().unwrap()).unwrap();
        for taken in ["-kept", "-1-kept"] {
            fs::write(PathBuf::from(format!("{}{taken}", hidden.display())), "taken").unwrap();
        }
    });
    assert_eq!(transfer(&d, false, &source, &cancel).0, 0);
    let left = names(&dest);
    assert!(left.len() == 3 && left.iter().all(|name| name.ends_with("-kept")), "{left:?}");
    assert_eq!(theirs_in(&dest), ["link"], "{left:?}");
}

// Any other refusal is said, since the leftover then keeps a name that only its content protects.
#[test]
fn a_leftover_that_cannot_be_renamed_says_so() {
    let d = TestDir::new("ownedsaid");
    let source = d.dir("source/item");
    std::os::unix::fs::symlink("nowhere", source.join("link")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let late = Arc::clone(&cancel);
    test_after_link(move |at| {
        late.store(true, Ordering::Release);
        fs::remove_file(at).unwrap();
        fs::write(at, "theirs").unwrap();
    });
    crate::backend::copyfile::test_fail_keep(libc::EIO);
    let said = refused(&source, &d.dir("dest"), &cancel);
    assert!(said.contains("could not be renamed to keep it"), "{said}");
    assert_eq!(theirs_in(&d.join("dest")), ["link"]);
}
