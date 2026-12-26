// After a failed Undo of a rename that went through temporary names, an equal file can have the name that an older or newer step has for another one.
use super::{date, mounted, redo, rename, set_date};
use crate::backend::undo::{Entry, Journal};
use crate::backend::{bulkrename, testdir::TestDir};
use std::fs;
use std::path::{Path, PathBuf};

fn bulk(journal: &mut Journal, dir: &Path, from: &[&str], to: &[&str]) {
    let paths = from.iter().map(|name| dir.join(name).display().to_string()).collect();
    let (steps, result) = bulkrename::bulk_work_for_test(paths, to.iter().map(|name| name.to_string()).collect());
    result.unwrap();
    journal.push(Entry { op: "bulkrename".into(), steps });
}

struct Share {
    dir: TestDir,
    journal: Journal,
    shared: bool,
}

impl Share {
    // Files with equal length and date, and one of them came from another folder in an older step.
    fn new(files: &[&str], moved_in: &str, shared: bool) -> Share {
        let dir = TestDir::new("undo-sshfs-unsure");
        fs::create_dir(dir.join("src")).unwrap();
        let first = dir.file("src/old", moved_in);
        let was = date(&first);
        for name in files.iter().filter(|name| **name != moved_in) {
            set_date(&dir.file(name, name), was);
        }
        let mut share = Share { journal: Journal::new(), dir, shared };
        if shared {
            share.dir.dir("runtime");
            share.reopen();
        }
        let to = share.at(moved_in);
        rename(&mut share.journal, &[(&first, &to)]);
        share
    }

    // Another window, which knows only what the file says.
    fn reopen(&mut self) {
        if self.shared {
            use std::os::unix::fs::PermissionsExt;
            let runtime = self.at("runtime");
            fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
            self.journal = Journal::new();
            self.journal.attach_test_shared(runtime);
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn text(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.at(name)).ok()
    }

    fn bulk(&mut self, from: &[&str], to: &[&str]) {
        bulk(&mut self.journal, self.dir.path(), from, to);
        for (from, to) in from.iter().zip(to) {
            assert_eq!(self.text(to).as_deref(), Some(*from));
        }
    }

    fn undo(&mut self) -> bool {
        let done = self.journal.undo().is_ok();
        self.reopen();
        done
    }
}

#[test]
fn an_older_undo_leaves_the_other_file_after_a_refused_chain() {
    for (shared, fstype) in [(false, "fuse.sshfs"), (true, "fuse.sshfs"), (true, "ext4")] {
        let mut share = Share::new(&["a", "c", "q"], "a", shared);
        let _mount = mounted(share.dir.path(), fstype);
        share.bulk(&["a", "c", "q"], &["b", "x", "a"]);
        fs::rename(share.at("x"), share.at("away")).unwrap();
        assert!(!share.undo(), "x is missing");
        assert!(!share.undo(), "q has the name a now");
        assert_eq!((share.text("a").as_deref(), share.text("b").as_deref()), (Some("q"), Some("a")), "{shared} {fstype}");
        assert!(!share.at("src/old").exists());
    }
}

// The file left its folder's name in a plain step before the swap, so only the new names of the swap show the danger.
#[test]
fn an_older_undo_leaves_a_file_that_the_swap_put_under_its_name() {
    let mut share = Share::new(&["a", "c", "q"], "a", true);
    let _mount = mounted(share.dir.path(), "fuse.sshfs");
    let (a, k) = (share.at("a"), share.at("k"));
    rename(&mut share.journal, &[(&a, &k)]);
    bulk(&mut share.journal, share.dir.path(), &["k", "c", "q"], &["q", "x", "a"]);
    fs::rename(share.at("x"), share.at("away")).unwrap();
    assert_eq!([share.undo(), share.undo(), share.undo()], [false; 3]);
    assert_eq!((share.text("a").as_deref(), share.text("q").as_deref()), (Some("q"), Some("a")));
}

#[test]
fn a_file_in_a_swapped_folder_is_not_taken_from_the_other_folder() {
    let dir = TestDir::new("undo-sshfs-unsure-folder");
    let mut journal = Journal::new();
    for folder in ["a", "b", "c"] { dir.dir(folder); }
    let first = dir.file("old", "a");
    set_date(&dir.file("b/in", "b"), date(&first));
    let _mount = mounted(dir.path(), "fuse.sshfs");
    rename(&mut journal, &[(&first, &dir.path().join("a/in"))]);
    bulk(&mut journal, dir.path(), &["a", "b", "c"], &["b", "a", "x"]);
    fs::rename(dir.path().join("x"), dir.path().join("away")).unwrap();
    assert!(journal.undo().is_err());
    assert!(journal.undo().is_err());
    assert!(!first.exists());
    assert_eq!(fs::read_to_string(dir.path().join("a/in")).unwrap(), "b");
}

// Here the Undo fails after the first look, so a Redo of a newer step goes too.
#[test]
fn a_late_failure_stops_the_older_undo_and_the_newer_redo() {
    for shared in [false, true] {
        let mut share = Share::new(&["a", "b", "c"], "a", shared);
        let _mount = mounted(share.dir.path(), "fuse.sshfs");
        share.bulk(&["a", "b", "c"], &["b", "a", "x"]);
        let (b, k) = (share.at("b"), share.at("k"));
        rename(&mut share.journal, &[(&b, &k)]);
        assert!(share.undo());
        fs::write(share.at("c"), "taken").unwrap();
        assert!(!share.undo(), "c is taken");
        assert!(redo(&mut share.journal).is_err(), "b can be another file now");
        assert!(!share.undo(), "a has the name b, {shared}");
        assert_eq!((share.text("a").as_deref(), share.text("b").as_deref()), (Some("b"), Some("a")));
        assert!(!share.at("src/old").exists() && !share.at("k").exists());
    }
}

// Before the first move every file is still where the swap put it, so a Redo of a newer step can go on.
#[test]
fn a_refused_undo_that_moved_nothing_keeps_the_redo() {
    let mut share = Share::new(&["a", "b", "c"], "a", true);
    let _mount = mounted(share.dir.path(), "fuse.sshfs");
    share.bulk(&["a", "b", "c"], &["b", "a", "x"]);
    let (b, k) = (share.at("b"), share.at("k"));
    rename(&mut share.journal, &[(&b, &k)]);
    assert!(share.undo());
    fs::rename(share.at("x"), share.at("away")).unwrap();
    assert!(!share.undo());
    redo(&mut share.journal).unwrap();
    assert_eq!(share.text("k").as_deref(), Some("a"));
}

// Other drives have inode numbers to go by, so a Redo there still finds the right file or refuses.
#[test]
fn a_late_failure_on_another_drive_keeps_the_redo() {
    for (fstype, kept) in [("fuse.sshfs", false), ("ext4", true)] {
        let mut share = Share::new(&["a", "b", "c"], "a", true);
        let _mount = mounted(share.dir.path(), fstype);
        share.bulk(&["a", "b", "c"], &["b", "a", "x"]);
        let (b, k) = (share.at("b"), share.at("k"));
        rename(&mut share.journal, &[(&b, &k)]);
        assert!(share.undo());
        fs::write(share.at("c"), "taken").unwrap();
        assert!(!share.undo());
        assert_eq!(redo(&mut share.journal).is_ok(), kept, "{fstype}");
        assert_eq!(share.text("k").as_deref(), kept.then_some("a"), "{fstype}");
    }
}
