// Recycled-inode redo tests kept as a submodule of redolink_record_tests so the record_tests filter matches all 11 tests.
use super::*;

fn spelled_exact(path: &Path) -> String {
    let (dev, ino, kind, len, mtime, changed, born) =
        ItemIdentity::inspect(path).unwrap().to_parts();
    let time = |(s, ns): (i64, i64)| format!("[{s},{ns}]");
    let (m, c) = (time(mtime), time(changed));
    let b = born.map_or_else(|| "null".to_string(), |(s, ns)| format!("[{s},{ns}]"));
    format!(r#"{{"d":{dev},"i":{ino},"k":{kind},"l":{len},"m":{m},"c":{c},"b":{b}}}"#)
}

// Synthesizes ext4 same-tick inode recycling: a redone link whose old recorded identity equals
// an earlier already-redone link on the undo stack must never rewrite that earlier undo entry.
#[test]
fn redo_recreated_link_keeps_earlier_undo_when_inode_is_recycled() {
    let root = TestDir::new("redolink-recycled");
    let (source, dir) = (root.file("source", "mine"), root.dir("A"));
    let (one, two) = (dir.join("one"), dir.join("two"));
    link::place(&LinkKind::Absolute, &source, &one, None).unwrap();
    let mut journal = Journal::new();
    journal.attach_test_shared(root.join("undo"));
    let (one_s, two_s, dir_s, src_s) = (
        one.display(),
        two.display(),
        dir.display(),
        source.display(),
    );
    let (recycled, src_id, dir_id) = (
        spelled_exact(&one),
        spelled_exact(&source),
        spelled_exact(&dir),
    );
    let undo_step = format!(
        r#"{{"k":"l","path":"{one_s}","id":{recycled},"src":"{src_s}","kind":"absolute"}}"#
    );
    let redo_step = format!(
        r#"{{"k":"l","path":"{two_s}","id":{recycled},"src":"{src_s}","kind":"absolute"}}"#
    );
    let redo_rec = format!(
        r#"{{"s":{redo_step},"in":{src_id},"parent":["{dir_s}",{dir_id}],"dir":{dir_id}}}"#
    );
    let text = format!(
        r#"{{"v":3,"gen":1,"jobGen":2,"undo":[{{"op":"link","steps":[{undo_step}]}}],"redo":[{{"op":"link","steps":[{redo_rec}]}}]}}"#
    );
    std::fs::write(root.join("undo").join(JOURNAL_FILE), text).unwrap();

    let (tx, _rx) = channel();
    assert_eq!(
        journal.redo(1, &AtomicBool::new(false), &tx).unwrap(),
        "link"
    );
    assert!(one.symlink_metadata().is_ok() && two.symlink_metadata().is_ok());
    assert_eq!(
        journal.undo().unwrap(),
        "link",
        "undoing the second link succeeds"
    );
    assert!(two.symlink_metadata().is_err());
    assert_eq!(
        journal.undo().unwrap(),
        "link",
        "undoing the first link still matches its untouched identity"
    );
    assert!(one.symlink_metadata().is_err());
}

// Direct ext4/filesystem fixture: a pending copy of `one` behind a redo of `two` whose old recorded identity
// equals `one`'s current recycled identity must NOT be rewritten when `two` is redone, so copying `one` succeeds.
#[test]
fn redo_pending_copy_of_one_survives_redo_of_two_with_recycled_identity() {
    let root = TestDir::new("redolink-pending-copy-recycled");
    let (source, dir) = (root.file("source", "mine"), root.dir("A"));
    let (one, two, copy) = (dir.join("one"), dir.join("two"), dir.join("copy"));
    std::fs::write(&one, "payload").unwrap();
    let mut journal = Journal::new();
    journal.attach_test_shared(root.join("undo"));
    let (one_s, two_s, copy_s, dir_s, src_s) = (
        one.display(),
        two.display(),
        copy.display(),
        dir.display(),
        source.display(),
    );
    let (recycled, src_id, dir_id) = (
        spelled_exact(&one),
        spelled_exact(&source),
        spelled_exact(&dir),
    );
    // Redo stack is oldest-first: copy of `one` is below link `two`, so `two` redoes first and `copy` second.
    let copy_step = format!(
        r#"{{"k":"cp","from":"{one_s}","to":"{copy_s}","src":{recycled},"made":{recycled}}}"#
    );
    let copy_rec = format!(r#"{{"s":{copy_step},"in":{recycled},"parent":["{dir_s}",{dir_id}]}}"#);
    let link_step = format!(
        r#"{{"k":"l","path":"{two_s}","id":{recycled},"src":"{src_s}","kind":"absolute"}}"#
    );
    let link_rec = format!(
        r#"{{"s":{link_step},"in":{src_id},"parent":["{dir_s}",{dir_id}],"dir":{dir_id}}}"#
    );
    let text = format!(
        r#"{{"v":3,"gen":1,"jobGen":2,"undo":[],"redo":[{{"op":"copy","steps":[{copy_rec}]}},{{"op":"link","steps":[{link_rec}]}}]}}"#
    );
    std::fs::write(root.join("undo").join(JOURNAL_FILE), text).unwrap();

    let (tx, _rx) = channel();
    assert_eq!(
        journal.redo(1, &AtomicBool::new(false), &tx).unwrap(),
        "link"
    );
    assert!(two.symlink_metadata().is_ok());
    assert_eq!(
        journal.redo(2, &AtomicBool::new(false), &tx).unwrap(),
        "copy",
        "pending copy of one must still expect one's unchanged identity"
    );
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "payload");
}
