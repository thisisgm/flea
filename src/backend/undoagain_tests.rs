// A refused Undo stays for one more try, in this window's own history and in the shared one.
use crate::backend::movebatch::ForceCopyGuard;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{moved, Entry, ItemIdentity, Journal, Step};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const NOTHING: &str = "there is nothing to undo";

fn window(d: &TestDir) -> Journal {
    let mut journal = Journal::new();
    let dir = d.dir("history");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    journal.attach_test_shared(dir);
    journal
}

fn both(name: &str, run: impl Fn(&TestDir, Journal)) {
    let d = TestDir::new(&format!("again-own-{name}"));
    run(&d, Journal::new());
    let d = TestDir::new(&format!("again-shared-{name}"));
    run(&d, window(&d));
}

fn entry(op: &str, steps: Vec<Step>) -> Entry {
    Entry { op: op.into(), steps }
}

fn shift(from: &Path, to: &Path) -> Step {
    let before = ItemIdentity::inspect(from).unwrap();
    std::fs::rename(from, to).unwrap();
    moved(from, to, before).unwrap()
}

// An older rename, then a move of f0, f1 and so on from `from` to `to`. Returns the first name of the renamed file.
fn history(d: &TestDir, journal: &mut Journal, files: usize) -> PathBuf {
    let old = d.file("old", "older");
    journal.push(entry("rename", vec![shift(&old, &d.join("renamed"))]));
    let (from, to) = (d.dir("from"), d.dir("to"));
    let steps = (0..files).map(|n| {
        let name = format!("f{n}");
        shift(&d.file(&format!("from/{name}"), &name), &to.join(&name))
    });
    journal.push(entry("move", steps.collect()));
    assert_eq!(std::fs::read_dir(from).unwrap().count(), 0);
    old
}

fn count(dir: PathBuf) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[test]
fn the_rest_of_a_move_goes_back_once_the_name_is_free() {
    for copies in [false, true] {
        both("rest", |d, mut journal| {
            let old = history(d, &mut journal, 6);
            let _copies = copies.then(ForceCopyGuard::hold);
            let theirs = d.file("from/f2", "theirs");
            let refused = journal.undo_with_progress(None).unwrap_err();
            assert_eq!((count(d.join("from")), count(d.join("to"))), (4, 3));
            assert!(journal.redo_info().is_err(), "half an operation is not for Redo");
            std::fs::rename(&theirs, d.join("kept")).unwrap();
            assert_eq!(journal.undo().unwrap(), "move");
            assert_eq!((refused.progress.retry, refused.progress.completed, refused.progress.total), (true, 3, 6));
            for n in 0..6 {
                let name = format!("f{n}");
                assert_eq!(std::fs::read_to_string(d.join("from").join(&name)).unwrap(), name);
            }
            assert_eq!(std::fs::read_to_string(d.join("kept")).unwrap(), "theirs");
            assert!(journal.redo_info().is_err(), "nor is its second half");
            assert_eq!(journal.undo().unwrap(), "rename");
            assert!(old.exists());
        });
    }
}

#[test]
fn a_second_try_without_progress_lets_older_steps_through() {
    both("stuck", |d, mut journal| {
        let old = history(d, &mut journal, 4);
        d.file("from/f1", "theirs");
        let refused = journal.undo_with_progress(None).unwrap_err();
        assert_eq!((refused.progress.retry, refused.progress.completed, refused.progress.total), (true, 2, 4));
        assert!(!journal.undo_with_progress(None).unwrap_err().progress.retry);
        assert_eq!(journal.undo().unwrap(), "rename");
        assert!(old.exists());
        assert_eq!(journal.undo().unwrap_err().msg, NOTHING);
        assert_eq!(std::fs::read_to_string(d.join("from/f1")).unwrap(), "theirs");
        assert_eq!((count(d.join("from")), count(d.join("to"))), (3, 2));
    });
}

#[test]
fn a_folder_that_was_away_takes_its_file_back() {
    both("away", |d, mut journal| {
        history(d, &mut journal, 1);
        std::fs::rename(d.join("from"), d.join("away")).unwrap();
        let refused = journal.undo_with_progress(None).unwrap_err();
        assert!(refused.progress.retry);
        assert_eq!(refused.progress.completed, 0);
        std::fs::rename(d.join("away"), d.join("from")).unwrap();
        assert_eq!(journal.undo().unwrap(), "move");
        assert_eq!(count(d.join("from")), 1);
    });
}

// A copy that was edited is not the copy any more, whatever happens later, so it does not stand in the way.
#[test]
fn a_changed_copy_is_not_tried_again() {
    both("changed", |d, mut journal| {
        let (source, copy) = (d.file("source", "one"), d.file("copy", "one"));
        let source_id = ItemIdentity::inspect(&source).unwrap();
        journal.push(entry("copy", vec![crate::backend::undo::copied(&source, &copy, source_id).unwrap()]));
        std::fs::write(&copy, "edited").unwrap();
        assert!(!journal.undo_with_progress(None).unwrap_err().progress.retry);
        assert_eq!(journal.undo().unwrap_err().msg, NOTHING);
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "edited");
    });
}

#[test]
fn a_copy_is_tried_again_when_its_folder_was_away_but_not_when_it_is_gone() {
    both("copy", |d, mut journal| {
        d.dir("into");
        let copy_one = |journal: &mut Journal| {
            let (source, copy) = (d.file("source", "one"), d.file("into/copy", "one"));
            let source_id = ItemIdentity::inspect(&source).unwrap();
            journal.push(entry("copy", vec![crate::backend::undo::copied(&source, &copy, source_id).unwrap()]));
            copy
        };
        let copy = copy_one(&mut journal);
        std::fs::rename(d.join("into"), d.join("away")).unwrap();
        assert!(journal.undo_with_progress(None).unwrap_err().progress.retry);
        std::fs::rename(d.join("away"), d.join("into")).unwrap();
        assert_eq!(journal.undo().unwrap(), "copy");
        assert!(!copy.exists());
        std::fs::remove_file(copy_one(&mut journal)).unwrap();
        assert!(!journal.undo_with_progress(None).unwrap_err().progress.retry);
        assert_eq!(journal.undo().unwrap_err().msg, NOTHING);
    });
}

// The second try would find a folder that changed since, and it must never remove what came into it.
#[test]
fn a_half_removed_folder_is_not_tried_again() {
    both("tree", |d, mut journal| {
        let source = d.dir("source");
        d.dir("copy/locked");
        d.file("copy/locked/f", "f");
        let locked = d.join("copy/locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let source_id = ItemIdentity::inspect(&source).unwrap();
        journal.push(entry("copy", vec![crate::backend::undo::copied(&source, &d.join("copy"), source_id).unwrap()]));
        let refused = journal.undo_with_progress(None);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!refused.unwrap_err().progress.retry);
        assert_eq!(journal.undo().unwrap_err().msg, NOTHING);
        assert!(locked.join("f").exists());
    });
}

#[test]
fn another_window_undoes_the_rest_and_a_newer_step_comes_first() {
    let d = TestDir::new("again-windows");
    let (mut one, mut two) = (window(&d), window(&d));
    history(&d, &mut one, 4);
    let theirs = d.file("from/f1", "theirs");
    assert!(one.undo_with_progress(None).unwrap_err().progress.retry);
    std::fs::remove_file(&theirs).unwrap();
    assert_eq!(two.undo().unwrap(), "move");
    assert!(two.redo_info().is_err());
    assert_eq!(count(d.join("from")), 4);

    // Window two does something while the Undo of window one runs, so the rest does not go on top of it.
    let new = d.file("new", "new");
    one.push(entry("move", vec![shift(&d.join("from/f0"), &d.join("to/f0"))]));
    d.file("from/f0", "theirs");
    let claimed = one.claim_undo_entry(None).unwrap();
    two.push(entry("rename", vec![shift(&new, &d.join("newer"))]));
    assert!(!one.reverse_claimed(claimed).unwrap_err().progress.retry);
    assert_eq!(one.undo().unwrap(), "rename");
    assert!(new.exists());
}

// A partial copy is undone from a list that only this process holds, so that list must outlive a refusal of a newer step.
#[test]
fn the_list_of_a_partial_copy_outlives_a_refusal() {
    let d = TestDir::new("again-manifest");
    let mut journal = window(&d);
    let moved_from = d.file("m", "m");
    let step = shift(&moved_from, &d.join("n"));
    let made = d.dir("made");
    let mut writer = crate::backend::copymanifest::writer_for(&made, &made).unwrap();
    let file = d.file("made/f", "f");
    writer.record(&file, &file.symlink_metadata().unwrap());
    let source_dir = d.dir("source");
    let source = ItemIdentity::inspect(&source_dir).unwrap();
    let copied = crate::backend::undo::copied_partial(&source_dir, &made, source, writer.finish().unwrap()).unwrap();
    journal.push(entry("move", vec![copied, step]));
    let theirs = d.file("m", "theirs");
    // Somebody's own file inside: without the list the check of the whole folder would refuse.
    let stray = d.file("made/stray", "stray");
    assert!(journal.undo_with_progress(None).unwrap_err().progress.retry);
    std::fs::remove_file(&theirs).unwrap();
    let _ = journal.undo();
    assert!(moved_from.exists() && stray.exists() && !file.exists());
}

#[test]
fn a_redo_published_during_undo_stays_on_top() {
    let d = TestDir::new("again-redo-order");
    let (mut one, mut two) = (window(&d), window(&d));
    history(&d, &mut one, 1);
    let spare = d.file("from/spare", "later");
    let target = d.join("from/f0");
    one.push(entry("rename", vec![shift(&spare, &target)]));
    assert_eq!(one.undo().unwrap(), "rename");
    let claimed = one.claim_undo_entry(None).unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    assert_eq!(two.redo(1, &cancel, &tx).unwrap(), "rename");
    one.reverse_claimed(claimed).unwrap_err();
    assert_eq!(two.undo().unwrap(), "rename");
    assert!(spare.exists() && !target.exists());
}

#[test]
fn shared_undo_retry_keeps_the_strict_v3_schema() {
    fn assert_v3(path: &Path, expected: &[&str]) {
        let bytes = std::fs::read_to_string(path).unwrap();
        let root = flea::jsondoc::parse(&bytes).unwrap();
        let fields = root.as_object().unwrap();
        assert!(fields.iter().all(|(key, _)| ["v", "gen", "jobGen", "undo", "redo"].contains(&key.as_str())));
        assert_eq!(root.get("v").unwrap().as_f64(), Some(3.0));
        let undo = root.get("undo").unwrap().as_array().unwrap();
        assert_eq!(undo.len(), expected.len());
        for (entry, &op) in undo.iter().zip(expected) {
            let fields = entry.as_object().unwrap();
            assert_eq!(fields.len(), 2, "v3 Undo entry must only contain op and steps: {fields:?}");
            assert_eq!(entry.get("op").unwrap().as_str(), Some(op));
            assert!(entry.get("steps").unwrap().as_array().is_some());
        }
        assert!(crate::backend::undocodec::decode(&bytes).is_some());
    }

    let d = TestDir::new("again-v3-schema");
    let mut journal = window(&d);
    history(&d, &mut journal, 1);
    let blocker = d.file("from/f0", "occupied");
    assert!(journal.undo_with_progress(None).unwrap_err().progress.retry);
    let path = d.join("history/undo-journal");
    assert_v3(&path, &["rename", "move"]);

    std::fs::remove_file(blocker).unwrap();
    assert_eq!(journal.undo().unwrap(), "move");
    assert_v3(&path, &["rename"]);
}

#[test]
fn concurrent_refusals_keep_newer_undo_on_top() {
    let d = TestDir::new("again-concurrent-refusals");
    let (mut one, mut two) = (window(&d), window(&d));
    let older = history(&d, &mut one, 1);
    let older_blocker = d.file("old", "older blocker");
    let newer_blocker = d.file("from/f0", "newer blocker");
    let newer = one.claim_undo_entry(None).unwrap();
    let older_claim = two.claim_undo_entry(None).unwrap();
    assert!(one.reverse_claimed(newer).unwrap_err().progress.retry);
    assert!(two.reverse_claimed(older_claim).unwrap_err().progress.retry);

    std::fs::remove_file(newer_blocker).unwrap();
    std::fs::remove_file(older_blocker).unwrap();
    assert_eq!(two.undo().unwrap(), "move");
    assert_eq!(std::fs::read_to_string(d.join("from/f0")).unwrap(), "f0");
    assert!(!older.exists());
    assert_eq!(one.undo().unwrap(), "rename");
    assert!(older.exists());
}

#[path = "undoagain_safety_tests.rs"]
mod safety;
