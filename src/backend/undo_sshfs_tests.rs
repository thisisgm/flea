// sshfs may show an untouched item under another inode number by the time Undo or Redo looks. A remade item with the same
// bytes and date stands for the new number, and a held mount table for the mount.
use super::ItemIdentity;
use crate::backend::undo::{Entry, Journal, Step, copied, moved};
use crate::error::FleaError;
use crate::backend::testdir::TestDir;
use crate::backend::{bulkrename, iomount, opsdispatch::Ops, renamecompat};
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{atomic::AtomicBool, mpsc::channel};
use std::time::SystemTime;

const OTHERS: [&str; 4] = ["ext4", "nfs4", "fuse.rclone", "fuse.gvfsd-fuse"];

#[path = "undo_sshfs_safety_tests.rs"]
mod safety;
#[path = "undo_sshfs_swap_tests.rs"]
mod swap;

fn mounted(at: &Path, fstype: &str) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {} / {} rw - {fstype} me@nas:/ rw\n",
        device(at), at.display()
    ))
}

fn device(path: &Path) -> String {
    crate::backend::mountinfo::dev_majmin(path.metadata().unwrap().dev())
}

fn date(path: &Path) -> SystemTime {
    path.metadata().unwrap().modified().unwrap()
}

fn set_date(path: &Path, date: SystemTime) {
    File::open(path).unwrap().set_modified(date).unwrap();
}

// The same item under a new number. The answer holds the old one open, so its number is not given out again.
fn renumber(path: &Path) -> File {
    let (was, old) = (date(path), File::open(path).unwrap());
    let before = ItemIdentity::inspect(path).unwrap();
    if path.is_dir() {
        let aside = path.with_extension("aside");
        std::fs::rename(path, &aside).unwrap();
        std::fs::create_dir(path).unwrap();
        for item in std::fs::read_dir(&aside).unwrap().flatten() {
            std::fs::rename(item.path(), path.join(item.file_name())).unwrap();
        }
        std::fs::remove_dir(&aside).unwrap();
    } else {
        let bytes = std::fs::read(path).unwrap();
        std::fs::remove_file(path).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    set_date(path, was);
    assert!(!before.same_item(&ItemIdentity::inspect(path).unwrap()));
    old
}

fn rename(journal: &mut Journal, pairs: &[(&Path, &Path)]) {
    let steps = pairs.iter().map(|(from, to)| {
        let before = ItemIdentity::inspect(from).unwrap();
        std::fs::rename(from, to).unwrap();
        moved(from, to, before).unwrap()
    });
    let steps = steps.collect();
    journal.push(Entry { op: "rename".into(), steps });
}

fn redo(journal: &mut Journal) -> Result<String, FleaError> {
    journal.redo(1, &AtomicBool::new(false), &channel().0)
}

#[test]
fn a_renamed_item_that_sshfs_numbers_anew_goes_back() {
    for folder in [false, true] {
        for fstype in OTHERS.iter().chain(&["fuse.sshfs"]) {
            let d = TestDir::new("undo-sshfs-rename");
            let (from, to) = (d.join("a"), d.join("b"));
            if folder { d.dir("a"); d.file("a/in.txt", "in"); } else { d.file("a", "alpha"); }
            let _mount = mounted(d.path(), fstype);
            let mut journal = Journal::new();
            rename(&mut journal, &[(&from, &to)]);
            let _old = renumber(&to);
            let undone = journal.undo();
            assert_eq!(undone.is_ok(), *fstype == "fuse.sshfs", "{fstype} {folder}: {undone:?}");
            assert_eq!((from.exists(), to.exists()), (undone.is_ok(), undone.is_err()), "{fstype} {folder}");
        }
    }
}

#[test]
fn a_replaced_edited_or_deleted_item_is_left_alone_on_sshfs_too() {
    for fstype in ["ext4", "fuse.sshfs"] {
        for what in ["longer", "newer", "kind", "gone"] {
            let d = TestDir::new("undo-sshfs-replaced");
            let (from, to) = (d.file("a", "alpha"), d.join("b"));
            let _mount = mounted(d.path(), fstype);
            let mut journal = Journal::new();
            rename(&mut journal, &[(&from, &to)]);
            let was = date(&to);
            let _old = renumber(&to);
            match what {
                "longer" => { std::fs::write(&to, "alpha and more").unwrap(); set_date(&to, was); }
                "newer" => set_date(&to, was + std::time::Duration::from_secs(1)),
                "kind" => { std::fs::remove_file(&to).unwrap(); std::fs::create_dir(&to).unwrap(); set_date(&to, was); }
                _ => std::fs::remove_file(&to).unwrap(),
            }
            assert!(journal.undo().is_err(), "{fstype} {what}");
            assert_eq!((from.exists(), to.exists()), (false, what != "gone"), "{fstype} {what}");
        }
    }
}

// Undo renames the last step back first, and on sshfs that alone gives the staged file the next step names a new number.
#[test]
fn a_swap_goes_back_where_each_rename_gives_a_new_number() {
    let d = TestDir::new("undo-sshfs-swap");
    let (a, b) = (d.file("a", "aaa"), d.file("b", "bbb"));
    let mut ops = Ops::new(channel().0);
    let text = |p: &Path| p.to_str().unwrap().to_string();
    bulkrename::do_bulkrename(&mut Vec::new(), &mut ops, vec![text(&a), text(&b)], vec!["b".into(), "a".into()]);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "bbb");
    let _mount = mounted(d.path(), "fuse.sshfs");
    renamecompat::test_force_fallback(true);
    renamecompat::test_force_copy_fallback(true);
    let undone = ops.journal.undo();
    renamecompat::test_force_copy_fallback(false);
    renamecompat::test_force_fallback(false);
    undone.unwrap();
    assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap()), ("aaa".into(), "bbb".into()));
}

#[test]
fn a_new_folder_numbered_anew_goes_only_while_it_is_empty() {
    for (fstype, filled, goes) in [("fuse.sshfs", false, true), ("fuse.sshfs", true, false), ("ext4", false, false)] {
        let d = TestDir::new("undo-sshfs-mkdir");
        let path = d.dir("made");
        let _mount = mounted(d.path(), fstype);
        let mut journal = Journal::new();
        let identity = ItemIdentity::inspect(&path).unwrap();
        journal.push(Entry { op: "mkdir".into(), steps: vec![Step::MadeDir { path: path.clone(), identity }] });
        let _old = renumber(&path);
        if filled {
            let was = date(&path);
            std::fs::write(path.join("theirs"), "x").unwrap();
            set_date(&path, was);
        }
        assert_eq!(journal.undo().is_ok(), goes, "{fstype} {filled}");
        assert_eq!(path.exists(), !goes, "{fstype} {filled}");
    }
}

// Equal length and date do not prove that a file is the one made, so an Undo that deletes one or changes its mode refuses.
#[test]
fn an_undo_that_deletes_a_file_still_wants_its_number() {
    let d = TestDir::new("undo-sshfs-delete");
    let (source, copy, empty) = (d.file("a", "alpha"), d.file("copy", "alpha"), d.file("new", ""));
    let _mount = mounted(d.path(), "fuse.sshfs");
    let identity = |path: &Path| ItemIdentity::inspect(path).unwrap();
    let meta = copy.metadata().unwrap();
    let mode = meta.mode() & 0o7777;
    let steps = [
        copied(&source, &copy, identity(&source)).unwrap(),
        Step::MadeFile { path: empty.clone(), identity: identity(&empty) },
        Step::Mode { path: copy.clone(), before: 0o600, after: mode, dev: meta.dev(), ino: meta.ino(), born: None, generation: None },
    ];
    let _old = (renumber(&copy), renumber(&empty));
    for step in steps {
        let mut journal = Journal::new();
        journal.push(Entry { op: "copy".into(), steps: vec![step.clone()] });
        assert!(journal.undo().is_err(), "{step:?}");
    }
    assert!(copy.exists() && empty.exists());
    assert_eq!(copy.metadata().unwrap().mode() & 0o7777, mode);
}

// The first redone step moves the folder's date, so the new number has to be learned before it.
#[test]
fn a_redo_takes_the_new_numbers_of_its_files_and_their_folder() {
    for (fstype, edited, done) in [("fuse.sshfs", false, true), ("fuse.sshfs", true, false), ("ext4", false, false)] {
        let d = TestDir::new("redo-sshfs");
        d.dir("in");
        let (a, b) = (d.file("in/a", "aaa"), d.file("in/b", "bbb"));
        let (a2, b2) = (d.join("in/a2"), d.join("in/b2"));
        let _mount = mounted(d.path(), fstype);
        let mut journal = Journal::new();
        rename(&mut journal, &[(&a, &a2), (&b, &b2)]);
        journal.undo().unwrap();
        let folder = date(&d.join("in"));
        let _old = (renumber(&a), renumber(&b));
        set_date(&d.join("in"), folder);
        let _folder = renumber(&d.join("in"));
        if edited { std::fs::write(&b, "bbb and more").unwrap(); }
        let redone = redo(&mut journal);
        assert_eq!(redone.is_ok(), done, "{fstype} {edited}: {redone:?}");
        assert_eq!((a2.exists(), b2.exists()), (done, done), "{fstype} {edited}");
    }
}
