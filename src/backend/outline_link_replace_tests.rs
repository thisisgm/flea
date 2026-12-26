//! A link that replaced an item, undone and redone: the item is in its own folder or in the Trash, and nowhere else.
use super::*;
use crate::backend::collide::STILL_IN_TRASH;
use crate::backend::homerestore::RESTORE_TAKEN;
use crate::backend::opsdispatch::run_link_held;
use crate::backend::undo::{privatedir::faults, Entry};
use crate::error::FleaError;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::sync::atomic::AtomicBool;

// The end of a refusal that leaves the step in the history.
const AGAIN: &str = "; Undo can be tried again";

#[path = "outline_link_recover_tests.rs"]
mod outline_link_recover_tests;

const OPS: [&str; 3] = ["relative", "absolute", "hard"];

struct Replaced {
    shown: Shown,
    journal: Journal,
    _trash: Trashed,
}

// The folder the link goes into: A itself, held as it was shown, or reached by name through a link or as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Held,
    Alias,
    // The mode A has: its owner may write to it and enter it, and not read it.
    Closed(u32),
}

// `one` in A is replaced by a link to the `one` beside A, and the steps are not journaled yet.
fn linked(op: &str, way: Way) -> (Shown, Trashed, Vec<Step>) {
    let mut shown = shown("outline-replace-pair", false);
    let trash = trash_root(&shown.root);
    let source = text(&shown.root.file("one", "mine"));
    shown.root.file("A/one", "original");
    match way {
        Way::Held => {}
        Way::Alias => {
            let alias = shown.root.join("alias");
            symlink(&shown.path, &alias).unwrap();
            shown.path = alias;
        }
        Way::Closed(mode) => set_mode(&shown.path, mode),
    }
    let policy = shown.replacing(std::slice::from_ref(&source));
    let (dest, held) = (shown.path.clone(), way == Way::Held);
    let selected = held.then(|| shown.selected());
    let done = run_link_held(op, vec![source], dest, policy, None, selected);
    assert_eq!((done.ok, done.failed), (1, 0), "{}", done.first_err);
    assert!(
        matches!(&done.steps[..], [Step::Trashed(_), Step::Linked { .. }]),
        "{:?}",
        done.steps
    );
    (shown, trash, done.steps)
}

fn journaled((shown, trash, steps): (Shown, Trashed, Vec<Step>), shared: bool) -> Replaced {
    let mut journal = Journal::new();
    if shared {
        journal.attach_test_shared(shown.root.join("undo"));
    }
    let op = "link".to_string();
    journal.push(Entry { op, steps });
    Replaced {
        shown,
        journal,
        _trash: trash,
    }
}

fn replaced(op: &str, way: Way, shared: bool) -> Replaced {
    journaled(linked(op, way), shared)
}

fn set_mode(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

impl Replaced {
    fn at(&self, name: &str) -> PathBuf {
        self.shown.root.join(name)
    }

    fn redo(&mut self) -> Result<String, FleaError> {
        self.journal.redo(1, &AtomicBool::new(false), &channel().0)
    }

    // A goes away and an empty folder takes its name, while a link to A is left as it is.
    fn swap(&self) -> impl FnOnce() + Send + 'static {
        let (real, moved) = (self.at("A"), self.shown.moved());
        self.shown.root.assert_contains(&real);
        move || {
            std::fs::rename(&real, &moved).unwrap();
            std::fs::create_dir(&real).unwrap();
        }
    }

    fn trashed(&self) -> Vec<String> {
        names(&self.at("Trash/files"))
    }

    #[track_caller]
    fn original_is_back_in(&self, folder: &Path, what: &str) {
        assert_eq!(names(folder), ["one"], "{what}");
        assert_eq!(read(&folder.join("one")), "original", "{what}");
        assert!(self.trashed().is_empty(), "{what}");
        assert!(names(&self.at("Trash/info")).is_empty(), "{what}");
    }
}

fn each(mut check: impl FnMut(&str, Way, bool, &str)) {
    for op in OPS {
        for way in [Way::Held, Way::Alias] {
            for shared in [false, true] {
                check(op, way, shared, &format!("{op} {way:?} {shared}"));
            }
        }
    }
}

// Undo holds the claimed link when A becomes was-A and an empty folder takes the name A.
#[test]
fn undo_of_a_replace_returns_the_original_to_its_own_folder_and_never_to_the_new_one() {
    each(|op, way, shared, what| {
        let mut made = replaced(op, way, shared);
        let swap = made.swap();
        faults::after_claim(move |_| swap());
        let undone = made.journal.undo();
        assert!(names(&made.at("A")).is_empty(), "{what} reached the new A");
        assert_eq!(undone.unwrap(), "link", "{what}");
        made.original_is_back_in(&made.shown.moved(), what);
        assert!(made.redo().is_err(), "{what}");
        assert!(names(&made.at("A")).is_empty(), "{what}");
        made.original_is_back_in(&made.shown.moved(), what);
    });
}

// The same swap, and someone's file takes the freed name in the folder that left: the original stays in the Trash.
#[test]
fn undo_of_a_replace_that_cannot_return_the_original_says_it_is_in_the_trash() {
    each(|op, way, shared, what| {
        let mut made = replaced(op, way, shared);
        let (swap, taken) = (made.swap(), made.shown.moved().join("one"));
        faults::after_claim(move |_| {
            swap();
            std::fs::write(taken, "second").unwrap();
        });
        let refused = made.journal.undo();
        assert!(names(&made.at("A")).is_empty(), "{what} reached the new A");
        let refused = refused.unwrap_err();
        assert_eq!(refused.msg, format!("{RESTORE_TAKEN}{AGAIN}"), "{what}");
        assert_eq!(refused.path, text(&made.shown.path.join("one")), "{what}");
        assert_eq!(read(&made.shown.moved().join("one")), "second", "{what}");
        assert_eq!(read(&made.at("Trash/files/one")), "original", "{what}");
    });
}

// The item is in another drive's Trash, which only gio lists: gio says where it is and never puts it back by its name.
// `taken` gives its name to someone's file in the folder that left.
fn undo_from_gio_s_trash(way: Way, listed: bool, taken: bool) {
    let mut linked = linked("hard", way);
    let root = &linked.0.root;
    let (drive, original) = (root.join("drive"), linked.0.path.join("one"));
    std::fs::rename(root.join("Trash"), &drive).unwrap();
    hometrash::set_test_trash_root(None);
    if let (false, Step::Trashed(entry)) = (listed, &mut linked.2[0]) {
        entry.uri.clear();
        entry.trashed_at = hometrash::deletion_date_local();
    }
    let kept = drive.join("files/one");
    let meta = kept.symlink_metadata().unwrap();
    let info = format!(
        "  id::file: l{}:{}\n  standard::target-uri: file://{}\n",
        meta.dev(),
        meta.ino(),
        kept.display()
    );
    let list = format!("trash:///one\t{}\n", original.display());
    trash::STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(std::rc::Rc::new(move |args: &[&str]| {
            let said = match args {
                ["trash", "--list"] => &list,
                ["info", ..] => &info,
                _ => panic!("gio ran: {args:?}"),
            };
            Some(std::process::Output {
                status: Default::default(),
                stdout: said.clone().into_bytes(),
                stderr: Vec::new(),
            })
        }));
    });
    let mut made = journaled(linked, false);
    let (swap, back) = (made.swap(), made.shown.moved().join("one"));
    let second = back.clone();
    faults::after_claim(move |_| {
        swap();
        if taken {
            std::fs::write(second, "second").unwrap();
        }
    });
    let undone = made.journal.undo();
    let what = format!("{way:?} {listed} {taken}: {undone:?}");
    assert!(names(&made.at("A")).is_empty(), "{what}");
    assert_eq!(undone.is_err(), taken, "{what}");
    assert_eq!(kept.exists(), taken, "{what}");
    assert_eq!(names(&drive.join("info")).is_empty(), !taken, "{what}");
    let there = if taken { "second" } else { "original" };
    assert_eq!(read(&back), there, "{what}");
}

#[test]
fn undo_of_a_replace_returns_an_original_that_only_gio_lists_through_the_held_folder() {
    for way in [Way::Held, Way::Alias] {
        for listed in [false, true] {
            for taken in [false, true] {
                undo_from_gio_s_trash(way, listed, taken);
            }
        }
    }
}

fn undone_and_redone(way: Way) {
    for op in OPS {
        for shared in [false, true] {
            let what = format!("{op} {way:?} {shared}");
            let mut made = replaced(op, way, shared);
            let link = made.at("A/one");
            for _ in 0..2 {
                assert_eq!(made.journal.undo().expect(&what), "link");
                assert_eq!(read(&link), "original", "{what}");
                assert!(made.trashed().is_empty(), "{what}");
                assert_eq!(made.redo().expect(&what), "link");
                assert_eq!(read(&link), "mine", "{what}");
                assert_eq!(made.trashed(), ["one"], "{what}");
            }
            assert_eq!(made.journal.undo().expect(&what), "link");
            set_mode(&made.at("A"), 0o755);
            made.original_is_back_in(&made.at("A"), &what);
        }
    }
}

#[test]
fn a_replace_is_undone_and_redone_as_often_as_asked() {
    undone_and_redone(Way::Held);
    undone_and_redone(Way::Alias);
}

// Making, taking back and making a link again needs no list of its folder, so one that cannot be read is no obstacle.
#[test]
fn a_folder_that_can_be_written_and_not_read_takes_a_link_its_undo_and_its_redo() {
    undone_and_redone(Way::Closed(0o300));
    // Another user may write here, so the private folder stands outside and copies what A gives its items.
    undone_and_redone(Way::Closed(0o330));
}

// `one` and `two` in A are replaced in one batch.
fn both_replaced(way: Way, shared: bool) -> Replaced {
    let mut made = replaced("hard", way, shared);
    made.journal.undo().unwrap();
    let sources = made.shown.sources();
    made.shown.root.file("A/two", "original");
    let policy = made.shown.replacing(&sources);
    let selected = (way == Way::Held).then(|| made.shown.selected());
    let dest = made.shown.path.clone();
    let done = run_link_held("hard", sources, dest, policy, None, selected);
    assert_eq!((done.ok, done.steps.len()), (2, 4), "{}", done.first_err);
    let (op, steps) = ("link".to_string(), done.steps);
    made.journal.push(Entry { op, steps });
    made
}

// Both originals return to one folder, which is synced once with the Trash's two and not once for each.
#[test]
fn undo_of_two_replaces_syncs_their_folder_once() {
    for shared in [false, true] {
        let mut made = both_replaced(Way::Held, shared);
        hometrash::test_take_folder_syncs();
        made.journal.undo().unwrap();
        assert_eq!(hometrash::test_take_folder_syncs(), (1, 3), "{shared}");
        assert_eq!(names(&made.at("A")), ["one", "two"]);
        assert_eq!(read(&made.at("A/two")), "original");
    }
}

// The source passed its check, and is written in place just before the hard link is made of it.
#[test]
fn redo_of_a_replace_that_refuses_an_edited_source_puts_the_original_back() {
    for way in [Way::Held, Way::Alias] {
        for shared in [false, true] {
            let what = format!("{way:?} {shared}");
            let mut made = replaced("hard", way, shared);
            made.journal.undo().unwrap();
            let source = made.at("one");
            let from = source.clone();
            faults::after_mkdir(move |_| std::fs::write(from, "mine, and longer").unwrap());
            let refused = made.redo().unwrap_err();
            made.original_is_back_in(&made.at("A"), &what);
            assert!(refused.msg.contains("source changed"), "{}", refused.msg);
            assert!(!refused.msg.contains("Trash"), "{}", refused.msg);
            assert_eq!(read(&source), "mine, and longer", "{what}");
            let nothing = made.journal.undo().unwrap_err();
            assert_eq!(nothing.msg, "there is nothing to undo", "{what}");
        }
    }
}

impl Replaced {
    // The same edit, and a second file takes the name the original left before the original can return to it.
    fn edit_and_take(&self, name: &str) -> impl FnOnce(&Path) + 'static {
        let (from, taken) = (self.at(name), self.at("A").join(name));
        move |_| {
            std::fs::write(from, "mine, and longer").unwrap();
            std::fs::write(taken, "second").unwrap();
        }
    }
}

#[test]
fn redo_of_a_replace_that_cannot_put_the_original_back_says_so_and_keeps_its_step() {
    for way in [Way::Held, Way::Alias] {
        for shared in [false, true] {
            let what = format!("{way:?} {shared}");
            let mut made = replaced("hard", way, shared);
            made.journal.undo().unwrap();
            let taken = made.at("A/one");
            faults::after_mkdir(made.edit_and_take("one"));
            let refused = made.redo().unwrap_err();
            assert_eq!(names(&made.at("A")), ["one"], "{what}");
            assert_eq!(read(&taken), "second", "{what}");
            assert_eq!(read(&made.at("Trash/files/one")), "original", "{what}");
            assert!(refused.msg.contains("source changed"), "{}", refused.msg);
            assert!(refused.msg.ends_with(STILL_IN_TRASH), "{}", refused.msg);
            assert_eq!(refused.path, text(&made.shown.path.join("one")), "{what}");
            // The step that was kept brings the original back once the name is free.
            made.shown.root.assert_contains(&taken);
            std::fs::remove_file(&taken).unwrap();
            assert_eq!(made.journal.undo().unwrap(), "link", "{what}");
            made.original_is_back_in(&made.at("A"), &what);
            // That was a recovery and not a link, so a redo has nothing to do again.
            let nothing = made.redo().unwrap_err();
            assert_eq!(nothing.msg, "there is nothing to redo", "{what}");
            made.original_is_back_in(&made.at("A"), &what);
        }
    }
}

// The link is staged in A when A becomes was-A and an empty folder takes the name A.
#[test]
fn redo_of_a_replace_in_a_folder_that_lost_its_name_returns_the_original_to_it() {
    each(|op, way, shared, what| {
        let mut made = replaced(op, way, shared);
        made.journal.undo().unwrap();
        let staged = made.shown.path.join("one.staged");
        test_hook::after_check(&staged, 1, made.swap());
        assert!(made.redo().is_err(), "{what}");
        assert!(names(&made.at("A")).is_empty(), "{what} reached the new A");
        made.original_is_back_in(&made.shown.moved(), what);
    });
}
