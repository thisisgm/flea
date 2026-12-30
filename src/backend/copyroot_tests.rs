use super::{test_after_publish, test_fail_settled};
use crate::backend::collide::{tests::owned, Policy};
use crate::backend::copyfile::{move_cross_device, test_after_link, test_before_folder_open, test_force_exdev, Progress};
use crate::backend::copymanifest::test_room;
use crate::backend::copystage::test_in_place;
use crate::backend::durable::Durability;
use crate::backend::opsreq::{run_transfer_listed, transferitem::partial_step, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Journal};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::channel, Arc};

// Two folders of one drive count as two drives, until the test ends.
pub(super) struct Drives;

impl Drives {
    pub(super) fn apart() -> Self {
        test_force_exdev(true);
        Self
    }
}

impl Drop for Drives {
    fn drop(&mut self) {
        test_force_exdev(false);
        test_in_place(false);
        test_room(None);
        crate::backend::unheld::test_force_linkless(false);
    }
}

pub(super) fn transfer(d: &TestDir, moving: bool, source: &Path, cancel: &Arc<AtomicBool>) -> (usize, Entry) {
    let (tx, rx) = channel();
    let checks = TransferChecks { selection: None, destination: None, collision: Policy::default() };
    run_transfer_listed(1, moving, owned(&[source]), d.dir("dest"), Arc::clone(cancel), tx, checks, None);
    rx.iter().find_map(|msg| match msg {
        OpMsg::TransferDone { ok, entry, .. } => Some((ok, entry)),
        _ => None,
    }).unwrap()
}

// The rename falls in a later clock tick, so every item is looked at, and the batch is cancelled just before that look. A copy is
// finished by then. A move still has to look at both folders before its source goes, so the cancel ends it with both kept.
#[test]
fn a_cancel_during_the_look_at_a_landed_folder_leaves_it_whole() {
    for moving in [false, true] {
        let d = TestDir::new("rootcancel");
        let (source, landed) = (d.dir("source/item"), d.join("dest/item"));
        fs::write(source.join("a"), "a").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let (at, late) = (landed.clone(), Arc::clone(&cancel));
        test_after_publish(move || {
            let was = ItemIdentity::inspect(&at).unwrap();
            while !ItemIdentity::inspect(&at).unwrap().changed_after(&was) {
                fs::set_permissions(&at, at.metadata().unwrap().permissions()).unwrap();
            }
            late.store(true, Ordering::Release);
        });
        let _drives = Drives::apart();
        let (ok, entry) = transfer(&d, moving, &source, &cancel);
        assert!(cancel.load(Ordering::Acquire), "the cancel came while the folder was looked at");
        assert_eq!((ok, source.join("a").exists(), landed.join("a").exists()), (usize::from(!moving), true, true), "moving {moving}");
        let mut journal = Journal::new();
        journal.push(entry);
        journal.undo().unwrap();
        assert_eq!((source.join("a").exists(), landed.exists()), (true, false), "moving {moving}");
    }
}

// The last look at the landed folder fails and another program's file or folder takes its name, so nothing tells them apart.
#[test]
fn undo_keeps_what_replaced_a_copied_folder_that_was_not_read() {
    for folder in [false, true] {
        let d = TestDir::new("rootunread");
        let (source, landed, aside) = (d.dir("source/item"), d.join("dest/item"), d.join("aside"));
        let theirs = if folder { landed.join("theirs") } else { landed.clone() };
        fs::write(source.join("a"), "a").unwrap();
        test_fail_settled();
        let file = theirs.clone();
        test_after_publish(move || {
            fs::rename(&landed, &aside).unwrap();
            if folder { fs::create_dir(&landed).unwrap(); }
            fs::write(&file, "theirs").unwrap();
        });
        let (ok, entry) = transfer(&d, false, &source, &Arc::new(AtomicBool::new(false)));
        let mut journal = Journal::new();
        if !entry.steps.is_empty() {
            journal.push(entry);
        }
        let refused = journal.undo();
        assert_eq!(fs::read_to_string(&theirs).ok().as_deref(), Some("theirs"), "folder {folder}");
        assert!(ok == 0 && refused.is_err(), "folder {folder}, ok {ok}");
    }
}

// The drive refuses a link in the folder, so the copy is a partial one, and it could not be read as it landed.
#[test]
fn undo_keeps_what_replaced_a_partial_copy_that_was_not_read() {
    for (redone, records) in [(false, true), (false, false), (true, false)] {
        let d = TestDir::new("rootpartial");
        let (source, landed, aside) = (d.dir("source/item"), d.join("dest/item"), d.join("aside"));
        fs::write(source.join("a"), "a").unwrap();
        std::os::unix::fs::symlink("a", source.join("link")).unwrap();
        let _drives = Drives::apart();
        let (cancel, mut journal) = (Arc::new(AtomicBool::new(false)), Journal::new());
        if redone {
            journal.push(transfer(&d, false, &source, &cancel).1);
            journal.undo().unwrap();
        }
        crate::backend::unheld::test_force_linkless(true);
        test_room((!records).then_some(0));
        test_fail_settled();
        let file = landed.clone();
        test_after_publish(move || {
            fs::rename(&file, &aside).unwrap();
            fs::write(&file, "theirs").unwrap();
        });
        if redone {
            let error = journal.redo(1, &cancel, &channel().0).unwrap_err();
            assert!(error.msg.contains("undo cannot remove the partial copy of item"), "{}", error.msg);
        } else {
            let entry = transfer(&d, false, &source, &cancel).1;
            assert!(entry.steps.is_empty(), "records {records}: {:?}", entry.steps);
            journal.push(entry);
        }
        let refused = journal.undo();
        assert_eq!(fs::read_to_string(&landed).ok().as_deref(), Some("theirs"), "redone {redone}, records {records}");
        assert!(refused.is_err() && source.join("link").is_symlink());
    }
}

// The folder is written in place with no room for its records, and another program's file takes the place of its link before
// the copy looks at it. The folder gets its mode last, so its change time covers that file too.
#[test]
fn undo_keeps_what_replaced_a_link_in_a_copy_without_records() {
    for redone in [false, true] {
        let d = TestDir::new("rootlink");
        let (source, landed) = (d.dir("source/item"), d.join("dest/item"));
        fs::create_dir(source.join("nested")).unwrap();
        std::os::unix::fs::symlink("nowhere", source.join("nested/link")).unwrap();
        let _drives = Drives::apart();
        let (cancel, mut journal) = (Arc::new(AtomicBool::new(false)), Journal::new());
        if redone {
            journal.push(transfer(&d, false, &source, &cancel).1);
            journal.undo().unwrap();
        }
        test_in_place(true);
        test_room(Some(0));
        test_after_link(|at| {
            fs::remove_file(at).unwrap();
            fs::write(at, "theirs").unwrap();
        });
        let said = if redone {
            journal.redo(1, &cancel, &channel().0).unwrap_err().msg
        } else {
            journal.push(transfer(&d, false, &source, &cancel).1);
            String::new()
        };
        let refused = journal.undo();
        let theirs = landed.join("nested/link");
        assert_eq!(fs::read_to_string(theirs).ok().as_deref(), Some("theirs"), "redone {redone}: {said}");
        assert!(refused.is_err() && (!redone || said.contains("undo cannot remove the partial copy of item")), "{said}");
    }
}

// The source gained a file, so the redone move is refused and its copy is whole. In place, the folder takes its mode under
// its public name.
#[test]
fn undo_takes_back_the_copy_of_a_refused_redo() {
    for in_place in [false, true] {
        let d = TestDir::new("rootredo");
        let (source, landed) = (d.dir("source/item"), d.join("dest/item"));
        fs::write(source.join("a"), "a").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o750)).unwrap();
        let _drives = Drives::apart();
        test_in_place(in_place);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut journal = Journal::new();
        journal.push(transfer(&d, true, &source, &cancel).1);
        journal.undo().unwrap();
        let gained = source.join("gained");
        test_after_publish(move || fs::write(gained, "gained").unwrap());
        let error = journal.redo(1, &cancel, &channel().0).unwrap_err();
        assert!(error.msg.ends_with("; both kept"), "{}", error.msg);
        assert_eq!(landed.metadata().unwrap().permissions().mode() & 0o777, 0o750);
        journal.undo().unwrap();
        assert_eq!((source.join("a").exists(), source.join("gained").exists(), landed.exists()), (true, true, false));
    }
}

// A move goes in place and is cancelled after some of its files landed, and the folder around the copy does not give it up.
#[test]
fn undo_takes_back_a_cancelled_copy_that_would_not_go() {
    let d = TestDir::new("rootkept");
    let (source, dest) = (d.dir("source/item"), d.dir("dest"));
    let landed = dest.join("item");
    for name in 0..10 {
        fs::write(source.join(name.to_string()), "ours").unwrap();
    }
    let _drives = Drives::apart();
    test_in_place(true);
    let (cancel, mut reports) = (AtomicBool::new(false), 0);
    let mut sink = |_, _| {
        reports += 1;
        if reports == 5 {
            fs::set_permissions(&dest, fs::Permissions::from_mode(0o500)).unwrap();
            cancel.store(true, Ordering::Release);
        }
    };
    let mut durability = Durability::begin(&dest);
    let mut p = Progress { cancel: &cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: None, durability: Some(&mut durability), for_move: true, copied_entries: 0 };
    let mut error = move_cross_device(&source, &landed, &mut p).unwrap_err();
    let step = partial_step(&source, ItemIdentity::inspect(&source).unwrap(), &mut p, &mut error);
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(landed.is_dir(), "the folder around the copy kept it");
    let mut journal = Journal::new();
    journal.push(Entry { op: "move".into(), steps: vec![step.unwrap_or_else(|| panic!("{}", error.msg))] });
    journal.undo().unwrap();
    assert_eq!((source.read_dir().unwrap().count(), landed.exists()), (10, false));
}

// The names of everything below a folder that holds what the other program wrote.
pub(super) fn theirs_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    crate::backend::copyfile::deep::walk(folder, &mut |named, at, meta| {
        if meta.is_file() && fs::read(at)? == b"theirs" {
            found.push(named.file_name().unwrap().to_string_lossy().into_owned());
        }
        Ok(())
    }).unwrap();
    found
}

// The drive takes no link, so the folder is a partial copy, and there was no room for its records. Its own change time covers
// the file that another program put in it, so nothing tells whose file that is.
#[test]
fn undo_keeps_a_file_put_in_a_partial_copy_without_records() {
    for redone in [false, true] {
        let d = TestDir::new("rootadded");
        let source = d.dir("source/item");
        fs::write(source.join("a"), "a").unwrap();
        std::os::unix::fs::symlink("a", source.join("link")).unwrap();
        let _drives = Drives::apart();
        let (cancel, mut journal) = (Arc::new(AtomicBool::new(false)), Journal::new());
        if redone {
            journal.push(transfer(&d, false, &source, &cancel).1);
            journal.undo().unwrap();
        }
        crate::backend::unheld::test_force_linkless(true);
        test_in_place(true);
        test_room(Some(0));
        test_before_folder_open(|at| fs::write(at.join("added"), "theirs").unwrap());
        let said = if redone {
            journal.redo(1, &cancel, &channel().0).unwrap_err().msg
        } else {
            let entry = transfer(&d, false, &source, &cancel).1;
            if !entry.steps.is_empty() {
                journal.push(entry);
            }
            String::new()
        };
        let refused = journal.undo();
        assert_eq!(theirs_in(&d.join("dest")), ["added"], "redone {redone}: {refused:?}");
        assert!(refused.is_err() && (!redone || said.contains("undo cannot remove the partial copy of item")), "{said}");
    }
}

// Another program's file takes the place of a link and the copy is cancelled right then. Neither the cleanup of the cancel nor
// Undo removes that file, in a folder under its own name and in a hidden one.
#[test]
fn a_cancel_keeps_what_replaced_a_copied_link() {
    for (in_place, moving) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = TestDir::new("rootcancelled");
        let source = d.dir("source/item");
        fs::write(source.join("a"), "a").unwrap();
        fs::create_dir(source.join("nested")).unwrap();
        std::os::unix::fs::symlink("nowhere", source.join("nested/link")).unwrap();
        let _drives = Drives::apart();
        test_in_place(in_place);
        let (cancel, mut journal) = (Arc::new(AtomicBool::new(false)), Journal::new());
        let late = Arc::clone(&cancel);
        test_after_link(move |at| {
            fs::remove_file(at).unwrap();
            fs::write(at, "theirs").unwrap();
            late.store(true, Ordering::Release);
        });
        let (ok, entry) = transfer(&d, moving, &source, &cancel);
        let what = format!("in place {in_place}, moving {moving}");
        assert_eq!((ok, theirs_in(&d.join("dest"))), (0, vec!["link".to_string()]), "{what}");
        // A later copy to this folder sweeps the hidden leftovers of copies that died, and this one is not among them.
        for left in fs::read_dir(d.join("dest")).unwrap() {
            let name = left.unwrap().file_name().into_string().unwrap();
            assert!(if in_place { name == "item" } else { name.ends_with("-kept") }, "{what}: {name}");
        }
        if !entry.steps.is_empty() {
            journal.push(entry);
        }
        let undone = journal.undo();
        assert_eq!(theirs_in(&d.join("dest")), ["link"], "{what}: {undone:?}");
        assert!(source.join("nested/link").is_symlink() && source.join("a").exists(), "{what}");
    }
}

// Undo copies a moved folder back from another drive, and another program's file takes the place of a link in it. The move
// back is refused, and its cleanup leaves that file alone.
#[test]
fn a_refused_undo_of_a_move_keeps_what_replaced_a_link() {
    use crate::backend::renamecompat::test_fail_renameat2;
    for in_place in [false, true] {
        let d = TestDir::new("rootback");
        let (source, landed) = (d.dir("source/item"), d.join("dest/item"));
        fs::create_dir(source.join("nested")).unwrap();
        std::os::unix::fs::symlink("nowhere", source.join("nested/link")).unwrap();
        let mut journal = Journal::new();
        journal.push(transfer(&d, true, &source, &Arc::new(AtomicBool::new(false))).1);
        assert!(landed.is_dir() && !source.exists());
        let _drives = Drives::apart();
        test_in_place(in_place);
        test_fail_renameat2(libc::EXDEV);
        test_after_link(|at| {
            fs::remove_file(at).unwrap();
            fs::write(at, "theirs").unwrap();
        });
        let refused = journal.undo();
        assert_eq!(theirs_in(&d.join("source")), ["link"], "in place {in_place}: {refused:?}");
        assert!(refused.is_err() && landed.join("nested/link").is_symlink(), "in place {in_place}");
    }
}
