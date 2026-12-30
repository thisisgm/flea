// The Undo of a copied folder: only while nothing in it changed since the copy.
use super::*;
use crate::backend::testdir::TestDir;

fn entry(op: &str, steps: Vec<Step>) -> Entry {
    Entry { op: op.to_string(), steps }
}

// The step of a finished copy, with its creation records.
fn copied_folder(source: &Path, copy: &Path) -> Step {
    let flag = std::sync::atomic::AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = crate::backend::copyfile::Progress { cancel: &flag, on_bytes: &mut sink, tree: None, partial: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
    crate::backend::copyfile::copy_any(source, copy, &mut p).expect("the copy this undo reverses");
    let made = crate::backend::copymanifest::finish_complete(p.manifest.take(), copy, p.copied_entries);
    copied_partial(source, copy, ItemIdentity::inspect(source).unwrap(), made).unwrap()
}

// Issue 111: the copied root keeps its own ctime while a file inside it is edited or a new one is
// added, so undo removed a tree the user had gone on working in, permanently and not to the trash.
#[test]
fn undoing_a_copied_folder_refuses_once_anything_inside_it_has_changed() {
    for change in ["edit", "add"] {
        let d = TestDir::new(&format!("undotree{change}"));
        let source = d.dir("source");
        std::fs::create_dir(source.join("nested")).unwrap();
        std::fs::write(source.join("nested/document.txt"), "as copied").unwrap();
        let copy = d.join("copy");
        let step = copied_folder(&source, &copy);
        // Measured: /tmp is tmpfs, whose timestamps are coarser than this test is fast, so the copy and
        // the edit landed on the same nanosecond and the change was indistinguishable from the copy.
        std::thread::sleep(std::time::Duration::from_millis(20));
        // A later edit and a later create both leave the root's own ctime exactly where the copy left it.
        match change {
            "edit" => std::fs::write(copy.join("nested/document.txt"), "the user's own work").unwrap(),
            _ => std::fs::write(copy.join("nested/new-work.txt"), "the user's own work").unwrap(),
        }
        let mut j = Journal::new();
        j.push(entry("copy", vec![step]));
        let e = j.undo().expect_err("must refuse rather than delete work done since the copy");
        assert_eq!(e.where_, "undo");
        // The distinctive half: the identity refusal beside it says "the copied item changed", so a
        // substring both carry would not say which guard answered.
        assert!(e.msg.contains("something inside the copied folder"), "{}", e.msg);
        // An edit moves the file's own ctime. The look ends at the first item too many, which it can meet before it has read that one.
        let named = e.path.strip_prefix(&*copy.to_string_lossy()).expect("a path in the copy");
        assert!(if change == "edit" { named == "/nested/document.txt" } else { ["", "/nested/new-work.txt"].contains(&named) }, "names what changed: {}", e.path);
        assert!(copy.join("nested").exists(), "the tree the user was working in is still there");
        match change {
            "edit" => assert_eq!(std::fs::read_to_string(copy.join("nested/document.txt")).unwrap(), "the user's own work"),
            _ => assert!(copy.join("nested/new-work.txt").exists(), "the new file survives the refusal"),
        }
    }
}

// A failed copy's tree can hold a file something else wrote into it mid-copy, so undo must refuse rather than remove it.
#[test]
fn undoing_a_failed_copy_keeps_a_file_something_else_put_inside_it() {
    let _in_place = crate::backend::copystage_tests::in_place();
    let d = TestDir::new("undopartialforeign");
    let source = d.dir("source");
    std::fs::create_dir(source.join("nested")).unwrap();
    std::fs::write(source.join("nested/a.bin"), "x".repeat(8)).unwrap();
    std::fs::write(source.join("nested/b.bin"), "y".repeat(16)).unwrap();
    let identity = ItemIdentity::inspect(&source).unwrap();
    let copy = d.join("copy");
    let flag = std::sync::atomic::AtomicBool::new(false);
    let mut planted = false;
    let mut sink = |_: u64, _: u64| {
        if planted {
            return;
        }
        planted = true;
        // Past a coarse-ctime kernel's tick, so the stray is provably newer than the copy's own folders.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let other = if copy.join("nested/a.bin").exists() { "b.bin" } else { "a.bin" };
        std::fs::write(copy.join("nested").join(other), "stray").unwrap();
    };
    let mut p = crate::backend::copyfile::Progress { cancel: &flag, on_bytes: &mut sink, tree: None, partial: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
    crate::backend::copyfile::copy_any(&source, &copy, &mut p).expect_err("the stray takes the second file's name");
    assert_eq!(p.partial, Some(copy.clone()), "the tree is the partial the journal records");
    let mut j = Journal::new();
    j.push(entry("copy", vec![copied(&source, &copy, identity).unwrap()]));
    j.undo().expect_err("the tree holds a file this operation never created");
    let strays = ["a.bin", "b.bin"].iter().filter(|name| std::fs::read_to_string(copy.join("nested").join(name)).ok().as_deref() == Some("stray")).count();
    assert_eq!(strays, 1, "the file something else wrote survives the undo");
}

// The control: a tree nobody touched is still the copy's own, so undo removes it the way it always did.
#[test]
fn undoing_a_copied_folder_nobody_touched_still_removes_it() {
    let d = TestDir::new("undotreeclean");
    let source = d.dir("source");
    std::fs::create_dir(source.join("nested")).unwrap();
    std::fs::write(source.join("nested/document.txt"), "as copied").unwrap();
    let copy = d.join("copy");
    let step = copied_folder(&source, &copy);
    let mut j = Journal::new();
    j.push(entry("copy", vec![step]));
    j.undo().expect("an untouched copy is still this operation's to remove");
    assert!(!copy.exists(), "the copy is gone and the source is untouched");
    assert!(source.join("nested/document.txt").exists());
}

// The assumption the guard rests on, asserted rather than trusted: the copy writes the root's own mode
// last, so no descendant it wrote can carry a ctime past the one the journal records for that root. A
// filesystem too coarse to tell them apart answers equal, which is what this compares.
#[test]
fn a_copy_leaves_no_descendant_newer_than_the_root_it_records() {
    let d = TestDir::new("undotreeorder");
    let source = d.dir("source");
    std::fs::create_dir(source.join("nested")).unwrap();
    std::fs::write(source.join("nested/document.txt"), "as copied").unwrap();
    std::os::unix::fs::symlink("document.txt", source.join("nested/link")).unwrap();
    let copy = d.join("copy");
    let flag = std::sync::atomic::AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    let mut p = crate::backend::copyfile::Progress { cancel: &flag, on_bytes: &mut sink, tree: None, partial: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
    crate::backend::copyfile::copy_any(&source, &copy, &mut p).expect("copy");
    let count = p.copied_entries;
    let root = ItemIdentity::inspect(&copy).unwrap().changed;
    assert_eq!(newer_inside(&copy, root, count).unwrap(), None, "the copy's own tree is never newer than its root");
}

// A history from before the count was kept says nothing about how many items the copy made, so the folder stays.
#[test]
fn undoing_a_copied_folder_without_records_or_count_leaves_it() {
    let d = TestDir::new("undotreeuncounted");
    let source = d.dir("source");
    std::fs::write(source.join("document.txt"), "as copied").unwrap();
    let copy = d.join("copy");
    copied_folder(&source, &copy);
    let mut j = Journal::new();
    j.push(entry("copy", vec![copied(&source, &copy, ItemIdentity::inspect(&source).unwrap()).unwrap()]));
    let refused = j.undo().unwrap_err();
    assert_eq!(refused.msg, "the record of this copied folder could not be read");
    assert!(copy.join("document.txt").exists());
}
