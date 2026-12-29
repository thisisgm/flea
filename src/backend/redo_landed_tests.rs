// What a redo journals when the item at its destination is not, or not only, what the redo put there.
use super::*;
use crate::backend::copyfile::{test_before_folder_open, test_cancel_after_write, test_force_exdev};
use crate::backend::copystage::test_in_place;
use crate::backend::testdir::TestDir;
use crate::backend::undo::Journal;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::channel;

// Two folders of one drive count as two drives, until the test ends.
struct Drives;

impl Drives {
    fn apart() -> Self {
        test_force_exdev(true);
        Self
    }
}

impl Drop for Drives {
    fn drop(&mut self) {
        test_force_exdev(false);
        test_in_place(false);
        test_cancel_after_write(false);
    }
}

// A transferred item that Undo took back, so the next redo puts it at the destination again.
fn undone(moving: bool, source: &Path, landed: &Path) -> Journal {
    let input = ItemIdentity::inspect(source).unwrap();
    if moving { fs::rename(source, landed).unwrap() } else { copy(source, landed) }
    let step = if moving { undo::moved(source, landed, input) } else { undo::copied(source, landed, input) };
    let mut journal = Journal::new();
    journal.push(Entry { op: if moving { "move" } else { "copy" }.into(), steps: vec![step.unwrap()] });
    journal.undo().unwrap();
    assert!(source.exists() && !landed.exists());
    journal
}

fn copy(source: &Path, landed: &Path) {
    if !source.is_dir() {
        fs::copy(source, landed).unwrap();
        return;
    }
    fs::create_dir(landed).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), landed.join(entry.file_name())).unwrap();
    }
}

// Another program takes the item's name as soon as the redo has landed it.
#[test]
fn undo_keeps_what_replaced_a_redone_item() {
    for (moving, folder) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = TestDir::new("redolanded");
        let (source, landed, aside) = (d.join("item"), d.dir("dest").join("item"), d.join("aside"));
        let theirs = if folder { landed.join("theirs") } else { landed.clone() };
        if folder {
            fs::create_dir(&source).unwrap();
            fs::write(source.join("a"), "ours").unwrap();
        } else {
            fs::write(&source, "ours").unwrap();
        }
        let mut journal = undone(moving, &source, &landed);
        let _drives = Drives::apart();
        let (at, file) = (landed.clone(), theirs.clone());
        let hook = preflight::on_after_rename(move |_| {
            fs::rename(&at, &aside).unwrap();
            if folder { fs::create_dir(&at).unwrap(); }
            fs::write(&file, "theirs").unwrap();
        });
        journal.redo(1, &AtomicBool::new(false), &channel().0).unwrap();
        drop(hook);
        let refused = journal.undo();
        assert_eq!(fs::read_to_string(&theirs).ok().as_deref(), Some("theirs"), "moving {moving}, folder {folder}");
        assert!(refused.is_err(), "moving {moving}, folder {folder}");
    }
}

// The copy goes in place and is cancelled, and the folder around it does not give it up. Its first items are gone by then.
#[test]
fn undo_takes_back_a_cancelled_redo_that_would_not_go() {
    for moving in [false, true] {
        let d = TestDir::new("redokept");
        let (source, dest) = (d.dir("item"), d.dir("dest"));
        let landed = dest.join("item");
        fs::write(source.join("a"), "ours").unwrap();
        fs::write(source.join("b"), "ours").unwrap();
        let mut journal = undone(moving, &source, &landed);
        let _drives = Drives::apart();
        test_in_place(true);
        test_cancel_after_write(true);
        let closed = dest.clone();
        test_before_folder_open(move |_| fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap());
        let error = journal.redo(1, &AtomicBool::new(false), &channel().0).unwrap_err();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(landed.is_dir(), "the folder around the copy kept it");
        journal.undo().unwrap_or_else(|e| panic!("moving {moving}: {}; {}", error.msg, e.msg));
        assert_eq!((source.join("a").exists(), source.join("b").exists(), landed.exists()), (true, true, false));
    }
}
