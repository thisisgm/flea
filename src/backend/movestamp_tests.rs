// A cross-device move of a folder takes away only what its copy holds (Loop 5, folder move data loss).
use super::super::{copy_any, finish_move, move_any, test_force_exdev, Progress};
use super::{begin, take};
use crate::backend::testdir::TestDir;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn moving<'a>(flag: &'a AtomicBool, sink: &'a mut dyn FnMut(u64, u64)) -> Progress<'a> {
    Progress {
        cancel: flag,
        on_bytes: sink,
        partial: None,
        tree: None,
        manifest: None,
        durability: None,
        for_move: true,
        copied_entries: 0,
    }
}

fn album(d: &TestDir) -> std::path::PathBuf {
    let tree = d.dir("album");
    std::fs::create_dir(tree.join("sub")).unwrap();
    std::fs::write(tree.join("a.txt"), "a").unwrap();
    std::fs::write(tree.join("sub/b.txt"), "b").unwrap();
    std::os::unix::fs::symlink("a.txt", tree.join("link")).unwrap();
    tree
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

// Copies as a move does, lets `edit` touch the source in the gap before the removal, then finishes the move.
fn finish_after(tag: &str, edit: fn(&Path)) -> (TestDir, String) {
    let d = TestDir::new(tag);
    let (tree, copy) = (album(&d), d.join("copy"));
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    copy_any(&tree, &copy, &mut moving(&flag, &mut sink)).expect("the copy lands");
    let seen = take().expect("a move notes what it copied");
    edit(&tree);
    let unmoved = finish_move(&tree, &copy, Some(&seen), None).expect_err("the source changed");
    assert!(
        unmoved.copy_to_undo,
        "the copy stays and undo can take it back"
    );
    assert_eq!(text(&copy.join("a.txt")), "a", "the copy stays whole");
    assert_eq!(
        text(&tree.join("sub/b.txt")),
        "b",
        "nothing of the source went"
    );
    (d, unmoved.error.msg)
}

const KEPT: &str = "changed during the move; both kept";

#[test]
fn a_file_added_after_the_copy_keeps_the_whole_source() {
    let (d, msg) = finish_after("stamp-added", |tree| {
        std::fs::write(tree.join("sub/new.txt"), "new").unwrap();
    });
    assert_eq!(msg, KEPT);
    assert_eq!(text(&d.join("album/sub/new.txt")), "new");
}

#[test]
fn a_file_edited_after_the_copy_keeps_the_whole_source() {
    let (d, msg) = finish_after("stamp-edited", |tree| {
        std::fs::write(tree.join("a.txt"), "edited").unwrap();
    });
    assert_eq!(msg, KEPT);
    assert_eq!(text(&d.join("album/a.txt")), "edited");
}

// Same length and an mtime put back, as an editor or rsync leaves it: only the ctime tells.
#[test]
fn an_edit_that_puts_the_mtime_back_is_still_seen() {
    let (d, msg) = finish_after("stamp-mtime", |tree| {
        let at = tree.join("a.txt");
        let was = at.metadata().unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&at, "z").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&at)
            .unwrap()
            .set_modified(was)
            .unwrap();
    });
    assert_eq!(msg, KEPT);
    assert_eq!(text(&d.join("album/a.txt")), "z");
}

#[test]
fn an_empty_folder_or_a_link_added_after_the_copy_keeps_the_source() {
    let (d, msg) = finish_after("stamp-folder", |tree| {
        std::fs::create_dir(tree.join("made")).unwrap();
    });
    assert_eq!(msg, KEPT);
    assert!(d.join("album/made").is_dir());
    let (d, msg) = finish_after("stamp-link", |tree| {
        std::os::unix::fs::symlink("b.txt", tree.join("sub/late")).unwrap();
    });
    assert_eq!(msg, KEPT);
    assert!(d.join("album/sub/late").symlink_metadata().is_ok());
}

// The same race through the whole move: a file lands in a folder whose listing the copy already read.
#[test]
fn a_file_added_while_the_move_copies_is_never_deleted() {
    let d = TestDir::new("stamp-live");
    let (tree, out) = (album(&d), d.dir("out"));
    let late = tree.join("late.txt");
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {
        if !late.exists() {
            std::fs::write(&late, "late").unwrap();
        }
    };
    test_force_exdev(true);
    let mut p = moving(&flag, &mut sink);
    let outcome = move_any(&tree, &out.join("album"), &mut p);
    let partial = p.partial.take();
    test_force_exdev(false);
    drop(p);
    assert!(
        late.exists(),
        "the added file is still where it was written"
    );
    if !out.join("album/late.txt").exists() {
        assert_eq!(outcome.expect_err("the source stays").msg, KEPT);
        assert_eq!(
            partial,
            Some(out.join("album")),
            "undo can take the copy back"
        );
        assert_eq!(text(&tree.join("a.txt")), "a");
    }
}

// Removing one name of a hard-linked file moves the ctime of the other, which is this move's own doing.
#[test]
fn a_folder_holding_two_names_of_one_file_moves_whole() {
    let d = TestDir::new("stamp-hardlink");
    let (tree, out) = (album(&d), d.dir("out"));
    std::fs::hard_link(tree.join("a.txt"), tree.join("again.txt")).unwrap();
    std::fs::hard_link(tree.join("a.txt"), tree.join("sub/deep.txt")).unwrap();
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    test_force_exdev(true);
    let outcome = move_any(&tree, &out.join("album"), &mut moving(&flag, &mut sink));
    test_force_exdev(false);
    outcome.expect("nothing else touched the folder");
    assert!(!tree.exists(), "the source went");
    for name in ["a.txt", "again.txt", "sub/deep.txt", "link"] {
        assert_eq!(text(&out.join("album").join(name)), "a", "{name}");
    }
}

// The check beside each unlink: what appears once the removal has begun stays, and the reason never claims the copy has it.
#[test]
fn a_file_added_once_the_removal_began_stays_and_says_so() {
    let d = TestDir::new("stamp-partway");
    let tree = album(&d);
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    copy_any(&tree, &d.join("copy"), &mut moving(&flag, &mut sink)).unwrap();
    let seen = take().unwrap();
    std::fs::write(tree.join("sub/new.txt"), "new").unwrap();
    let Err(super::super::Unremoved::Part(e)) = super::super::remove_moved(&tree, Some(&seen))
    else {
        panic!("the folder's own files went before the added one was met");
    };
    assert_eq!(
        e.msg,
        "changed during the move; part of it was removed, and the rest stays where it was"
    );
    assert_eq!(text(&tree.join("sub/new.txt")), "new");
}

// What a test does to the source tree in the gap it names.
type Edit = fn(&Path);

// Copies as a move does and passes the walk of the whole source, so what `edit` does lands in the gap before the removal.
fn edited_after_the_walk(tag: &str, edit: Edit) -> (TestDir, super::Stamps, String) {
    let d = TestDir::new(tag);
    let tree = album(&d);
    std::fs::hard_link(tree.join("a.txt"), d.join("outside.txt")).unwrap();
    std::fs::write(tree.join("pair.txt"), "p").unwrap();
    std::fs::hard_link(tree.join("pair.txt"), tree.join("sub/pair.txt")).unwrap();
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    copy_any(&tree, &d.join("copy"), &mut moving(&flag, &mut sink)).unwrap();
    let seen = take().unwrap();
    seen.unchanged(&tree, &AtomicBool::new(false)).unwrap();
    edit(&tree);
    let (Err(super::super::Unremoved::Part(e)) | Err(super::super::Unremoved::Whole(e))) =
        super::super::remove_moved(&tree, Some(&seen))
    else {
        panic!("the edit went with the source");
    };
    (d, seen, e.msg)
}

// Same length and the mtime put back, which only the ctime tells apart.
fn rewrite(at: &Path) {
    let was = at.metadata().unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(at, "z").unwrap();
    let file = std::fs::File::options().write(true).open(at).unwrap();
    file.set_modified(was).unwrap();
}

#[test]
fn an_edit_after_the_walk_that_puts_the_mtime_back_is_never_deleted() {
    // One name, one name in the move and one outside it, and two names in the move of which none has gone yet.
    let edits: [(&str, Edit); 3] = [
        ("sub/b.txt", |tree| rewrite(&tree.join("sub/b.txt"))),
        ("a.txt", |tree| rewrite(&tree.join("a.txt"))),
        ("pair.txt", |tree| rewrite(&tree.join("pair.txt"))),
    ];
    for (name, edit) in edits {
        let (d, seen, msg) = edited_after_the_walk("stamp-gap", edit);
        assert!(msg.starts_with("changed during the move"), "{name}: {msg}");
        assert!(!seen.unsure.get(), "{name}: a look at a local disk is sure, so the copy can go back");
        let at = d.join("album").join(name);
        assert_eq!(text(&at), "z", "{name} stays");
        assert!(!seen.holds(&at, &at.symlink_metadata().unwrap()), "{name}");
    }
}

// The first name goes, which moves the ctime of the second; only an edit after that may keep the second.
#[test]
fn an_edit_to_a_hard_link_once_its_other_name_went_is_never_deleted() {
    for edited in [false, true] {
        let d = TestDir::new("stamp-second-name");
        let tree = album(&d);
        let (first, second) = (tree.join("sub/pair.txt"), tree.join("pair.txt"));
        std::fs::write(&second, "p").unwrap();
        std::fs::hard_link(&second, &first).unwrap();
        let flag = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        copy_any(&tree, &d.join("copy"), &mut moving(&flag, &mut sink)).unwrap();
        let seen = take().unwrap();
        seen.unchanged(&tree, &AtomicBool::new(false)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        super::deep::remove_counting(&tree.join("sub"), false, &mut 0, Some(&seen)).unwrap();
        assert!(!first.exists());
        let now = second.symlink_metadata().unwrap();
        assert!(seen.holds(&second, &now), "the removal's own ctime");
        if edited {
            rewrite(&second);
        }
        let removed = super::super::remove_moved(&tree, Some(&seen));
        assert_eq!(removed.is_err(), edited);
        assert_eq!(second.exists(), edited);
        if edited {
            assert_eq!(text(&second), "z", "the edit stays");
        }
    }
}

#[test]
fn an_empty_folder_made_after_the_walk_is_never_deleted() {
    for name in ["made", "sub/made"] {
        let edit: Edit = match name {
            "made" => |tree| std::fs::create_dir(tree.join("made")).unwrap(),
            _ => |tree| std::fs::create_dir(tree.join("sub/made")).unwrap(),
        };
        let (d, _, msg) = edited_after_the_walk("stamp-made", edit);
        assert!(msg.starts_with("changed during the move"), "{name}: {msg}");
        assert!(d.join("album").join(name).is_dir(), "{name} stays");
    }
}

// Notes are kept for a move alone, and a failed copy leaves none for the next one.
#[test]
fn a_plain_copy_and_a_failed_move_leave_no_notes() {
    let d = TestDir::new("stamp-none");
    let tree = album(&d);
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = moving(&flag, &mut sink);
    p.for_move = false;
    copy_any(&tree, &d.join("copy"), &mut p).unwrap();
    assert!(take().is_none(), "a plain copy notes nothing");
    p.for_move = true;
    copy_any(&tree, &d.join("copy"), &mut p).expect_err("the name is taken");
    assert!(take().is_none(), "a failed move drops its notes");
    p.for_move = true;
    copy_any(&tree, &d.join("again"), &mut p).unwrap();
    let seen = take().unwrap();
    assert!(seen.unchanged(&tree, &AtomicBool::new(false)).is_ok());
    assert_eq!(seen.unchanged(&tree, &AtomicBool::new(true)).unwrap_err().to_string(), "cancelled");
    begin();
    assert!(
        take().is_some_and(|seen| seen.unchanged(&tree, &AtomicBool::new(false)).is_err()),
        "an empty note set vouches for nothing"
    );
}

#[test]
fn source_discovery_stops_at_the_first_excess_entry_or_cancel() {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    let d = TestDir::new("source-discovery");
    let root = d.dir("source");
    begin();
    super::note(&root, &root.symlink_metadata().unwrap());
    let stamps = take().unwrap();
    for index in 0..100 {
        std::fs::create_dir(root.join(index.to_string())).unwrap();
    }
    for stop in [false, true] {
        let seen = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (count, flag) = (seen.clone(), cancel.clone());
        let result = super::deep::count_discovery(move || {
            count.fetch_add(1, Ordering::Relaxed);
            flag.store(stop, Ordering::Relaxed);
        }, || stamps.unchanged(&root, &cancel));
        assert_eq!(seen.load(Ordering::Relaxed), 1);
        let error = result.unwrap_err();
        assert_eq!(error.to_string() == "cancelled", stop);
    }
}
