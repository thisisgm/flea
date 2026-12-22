//! A link's undo and its redo: neither touches what took a name, and a redo lands only in the folder that was recorded.
use super::*;
use crate::backend::opsreq::destdir::test_hook;
use crate::backend::renamecompat::{test_fail_renameat2, EOPNOTSUPP};
use crate::backend::testdir::TestDir;
use crate::backend::undo::privatedir::faults;
use crate::backend::undo::{Entry, Journal};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

const KINDS: [LinkKind; 3] = [LinkKind::Relative, LinkKind::Absolute, LinkKind::Hard];

struct Made {
    root: TestDir,
    // The folder the link is in and the link itself, whose source is `source` beside that folder.
    dir: PathBuf,
    link: PathBuf,
    journal: Journal,
}

// One journaled link in A, reached by its own name or through a link to A.
fn made(kind: &LinkKind, through_link: bool) -> Made {
    let root = TestDir::new("redolink");
    let (source, real) = (root.file("source", "mine"), root.dir("A"));
    let dir = if through_link {
        let alias = root.join("alias");
        symlink(&real, &alias).unwrap();
        alias
    } else {
        real
    };
    let link = dir.join("one");
    let (identity, left) = link::place(kind, &source, &link, None).unwrap();
    assert_eq!(left, None);
    let mut journal = Journal::new();
    journal.push(Entry {
        op: "link".into(),
        steps: vec![Step::Linked {
            path: link.clone(),
            identity,
            source,
            kind: kind.clone(),
        }],
    });
    Made {
        root,
        dir,
        link,
        journal,
    }
}

impl Made {
    fn redo(&mut self) -> Result<String, FleaError> {
        let (tx, _rx) = channel();
        self.journal.redo(1, &AtomicBool::new(false), &tx)
    }

    // A becomes B and another A is made, while a link to A is left alone.
    fn swap(&self) -> impl FnOnce() + Send + 'static {
        let (real, moved) = (self.root.join("A"), self.root.join("B"));
        self.root.assert_contains(&real);
        move || {
            std::fs::rename(&real, &moved).unwrap();
            std::fs::create_dir(&real).unwrap();
        }
    }

    #[track_caller]
    fn both_folders_are_empty(&self, what: &str) {
        for name in ["A", "B"] {
            assert!(names(&self.root.join(name)).is_empty(), "{what}: {name}");
        }
    }

    // Someone moves the link aside and gives its name to a file of their own.
    fn steal(&self) -> impl FnOnce() + Send + 'static {
        self.root.assert_contains(&self.link);
        let (link, aside) = (self.link.clone(), self.root.join("aside"));
        move || {
            std::fs::rename(&link, &aside).unwrap();
            std::fs::write(&link, "sentinel").unwrap();
        }
    }

    #[track_caller]
    fn sentinel_stands(&self, what: &str) {
        assert_eq!(names(&self.dir), ["one"], "{what}");
        let there = std::fs::read_to_string(&self.link).unwrap();
        assert_eq!(there, "sentinel", "{what}");
        assert!(self.root.join("aside").symlink_metadata().is_ok(), "{what}");
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// The link passed undo's own check, and its name is given away before the link is taken.
#[test]
fn undo_of_a_link_keeps_a_file_that_took_its_name() {
    for kind in KINDS {
        for redone in [false, true] {
            let mut made = made(&kind, false);
            if redone {
                made.journal.undo().unwrap();
                assert!(names(&made.dir).is_empty(), "{kind:?}");
                made.redo().unwrap();
            }
            test_hook::after_check(&made.link, 1, made.steal());
            let refused = made.journal.undo().unwrap_err();
            made.sentinel_stands(&format!("{kind:?} {redone}: {}", refused.msg));
            assert!(refused.msg.contains("left it in place"), "{}", refused.msg);
        }
    }
}

// The guard on a hard link's last name holds for the claimed link too, not only for the look before it.
#[test]
fn undo_of_a_hard_link_keeps_the_last_name_when_the_source_goes_late() {
    for replaced in [false, true] {
        let mut made = made(&LinkKind::Hard, false);
        let source = made.root.join("source");
        made.root.assert_contains(&source);
        test_hook::after_check(&made.link, 1, move || {
            std::fs::remove_file(&source).unwrap();
            if replaced {
                std::fs::write(&source, "another").unwrap();
            }
        });
        let refused = made.journal.undo().unwrap_err();
        assert!(refused.msg.contains("the last name"), "{}", refused.msg);
        assert_eq!(names(&made.dir), ["one"]);
        assert_eq!(std::fs::read_to_string(&made.link).unwrap(), "mine");
    }
}

// The link could not go back, because its name was taken twice, so the refusal says where it is.
#[test]
fn undo_of_a_link_names_an_item_it_had_to_keep() {
    let mut made = made(&LinkKind::Absolute, false);
    let steal = made.steal();
    test_hook::after_check(&made.link, 1, move || {
        steal();
        // The claim is the next atomic rename and must work; the return after it must not.
        faults::after_claim(|_| test_fail_renameat2(EOPNOTSUPP));
    });
    let refused = made.journal.undo().unwrap_err();
    let (_, kept) = refused.msg.split_once("was kept as ").unwrap();
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "sentinel");
}

#[test]
fn redo_makes_the_link_again_in_its_folder_and_through_a_link_to_it() {
    for kind in KINDS {
        for through_link in [false, true] {
            let mut made = made(&kind, through_link);
            made.journal.undo().unwrap();
            assert!(names(&made.dir).is_empty());
            made.redo().unwrap();
            assert_eq!(names(&made.dir), ["one"], "{kind:?} {through_link}");
            assert_eq!(std::fs::read_to_string(&made.link).unwrap(), "mine");
            made.journal.undo().unwrap();
            assert!(names(&made.dir).is_empty(), "{kind:?} {through_link}");
        }
    }
}

// The link is staged in A, A is renamed to B, and an empty folder is given A's name before the link has its own.
#[test]
fn redo_never_lands_a_link_in_a_folder_that_took_the_name() {
    for kind in KINDS {
        for through_link in [false, true] {
            let mut made = made(&kind, through_link);
            made.journal.undo().unwrap();
            let (dir, moved) = (made.dir.clone(), made.root.join("B"));
            made.root.assert_contains(&dir);
            test_hook::after_check(&made.link.with_extension("staged"), 1, move || {
                std::fs::rename(&dir, &moved).unwrap();
                std::fs::create_dir(&dir).unwrap();
            });
            let refused = made.redo().unwrap_err();
            assert_eq!(refused.msg, REPLACED, "{kind:?} {through_link}");
            assert!(names(&made.dir).is_empty(), "{kind:?} reached the new A");
            let moved = made.root.join("B");
            assert!(names(&moved).is_empty(), "{kind:?} was left behind");
            assert!(made.journal.is_empty(), "nothing landed to journal");
        }
    }
}

// The link has its name, and someone gives that name to a file of theirs before redo looks at it.
#[test]
fn redo_never_adopts_nor_removes_a_file_that_took_the_link_s_name() {
    for kind in KINDS {
        let mut made = made(&kind, false);
        made.journal.undo().unwrap();
        test_hook::after_check(&made.link, 1, made.steal());
        let refused = made.redo().unwrap_err();
        made.sentinel_stands(&format!("{kind:?}: {}", refused.msg));
        assert!(refused.msg.contains(link::TAKEN), "{}", refused.msg);
        assert!(made.journal.is_empty(), "{kind:?} journaled the file");
    }
}

#[path = "redolink_record_tests.rs"]
mod record_tests;
