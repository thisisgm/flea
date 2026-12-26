use super::*;
use crate::backend::bulkrename;
use crate::backend::renamecompat::{batch::fake, test_before_fallback_link, test_fail_hard_link, test_force_fallback};
use crate::backend::testdir::TestDir;
use std::path::PathBuf;

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

// Files named a, b, c, ... that hold their own first name, renamed in one go.
fn renamed(dir: &TestDir, names: &[&str]) -> Entry {
    let first = ["a", "b", "c", "d"];
    let paths = first[..names.len()].iter().map(|n| dir.file(n, n).display().to_string());
    let (steps, result) = bulkrename::bulk_work_for_test(
        paths.collect(),
        names.iter().map(|n| n.to_string()).collect(),
    );
    result.unwrap();
    Entry { op: "bulkrename".into(), steps }
}

fn staged(entry: &Entry) -> Vec<PathBuf> {
    let to = |step: &Step| match step {
        Step::Moved { to, .. } => to.clone(),
        _ => panic!("only moves"),
    };
    entry.steps.iter().map(to).filter(|path| temporary(path)).collect()
}

fn hidden(dir: &TestDir) -> usize {
    std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|item| temporary(&item.as_ref().unwrap().path()))
        .count()
}

// Runs the Undo and calls act once, right after the move with this number.
fn undo_with(entry: &Entry, at: usize, act: impl FnOnce()) -> (usize, FleaError) {
    let (mut count, mut act) = (0, Some(act));
    let error = run(entry, "", &mut |_, _| {
        count += 1;
        if count == at
            && let Some(act) = act.take()
        {
            act();
        }
    })
    .unwrap_err();
    (count, error)
}

#[test]
fn an_interrupted_rename_keeps_the_step_by_step_undo() {
    let dir = TestDir::new("undo-staged-partial");
    let mut entry = renamed(&dir, &["b", "a", "d", "c"]);
    assert!(handles(&entry));
    entry.steps.truncate(4);
    assert!(!handles(&entry), "four files are still under temporary names");
    let plain = TestDir::new("undo-staged-plain");
    assert!(!handles(&renamed(&plain, &["x", "y"])), "no temporary names");
}

#[test]
fn bulk_undo_refuses_missing_or_replaced_source_before_moving_anything() {
    for replace in [false, true] {
        let dir = TestDir::new("undo-staged-first");
        let entry = renamed(&dir, &["b", "a"]);
        std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
        if replace {
            dir.file("b", "theirs");
        }
        let (moves, error) = undo_with(&entry, 0, || {});
        assert_eq!((moves, hidden(&dir)), (0, 0));
        assert_eq!(text(&dir.path().join("a")), "b");
        assert_eq!(error.path, dir.path().join("b").display().to_string());
    }
}

#[test]
fn a_put_back_never_replaces_a_file_that_took_the_name() {
    let dir = TestDir::new("undo-staged-taken");
    let entry = renamed(&dir, &["b", "a"]);
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let (new, away) = (a.clone(), dir.path().join("away"));
    let (_, error) = undo_with(&entry, 1, || {
        std::fs::rename(&b, &away).unwrap();
        test_force_fallback(true);
        test_fail_hard_link(Some(libc::EOPNOTSUPP));
        test_before_fallback_link(Some(Box::new(move || std::fs::write(new, "theirs").unwrap())));
    });
    test_force_fallback(false);
    test_fail_hard_link(None);
    test_before_fallback_link(None);
    if a.exists() {
        assert_eq!(text(&a), "theirs");
    }
    assert_eq!((text(&away), hidden(&dir)), ("a".into(), 1));
    let place = &staged(&entry)[1];
    assert_eq!(text(place), "b");
    assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
}

#[test]
fn a_put_back_leaves_a_file_that_somebody_else_put_there() {
    let dir = TestDir::new("undo-staged-theirs");
    let entry = renamed(&dir, &["b", "a"]);
    let places = staged(&entry);
    std::fs::write(&places[0], "in the way").unwrap();
    let saved = dir.path().join("saved");
    let (_, error) = undo_with(&entry, 1, || {
        std::fs::rename(&places[1], &saved).unwrap();
        std::fs::write(&places[1], "theirs").unwrap();
    });
    assert_eq!((text(&places[1]), text(&saved)), ("theirs".into(), "b".into()));
    assert!(!dir.path().join("a").exists());
    assert!(error.msg.contains(&places[1].display().to_string()), "{}", error.msg);
}

// sshfs can show the old item until the move, so somebody else's file may be what landed. It goes back to its own name.
#[test]
fn an_item_that_landed_as_another_one_goes_back() {
    let dir = TestDir::new("undo-staged-landed");
    let place = dir.file(&format!("{TEMP_PREFIX}1-0-1"), "theirs");
    let shown = dir.path().join("a");
    let seen = look(&place, "").unwrap();
    let mut live = BTreeMap::from([(place.as_path(), Landed { home: &shown, seen: Some(seen) })]);
    put_back(&place, &mut live, &RenameBatch::default(), "", &mut |_, _| {});
    assert!(live.is_empty() && !place.exists());
    assert_eq!(text(&shown), "theirs");
}

// a, b, c became b, c, x. One old name is taken again while its file waits under a temporary name.
#[test]
fn a_late_failure_hides_nothing() {
    for (taken, left) in [("b", ["a", "theirs", "b", "c"]), ("c", ["a", "b", "theirs", "c"])] {
        let dir = TestDir::new("undo-staged-late");
        let entry = renamed(&dir, &["b", "c", "x"]);
        let taken = dir.path().join(taken);
        let (_, error) = undo_with(&entry, 3, || std::fs::write(&taken, "theirs").unwrap());
        assert_eq!(error.path, taken.display().to_string());
        assert_eq!(hidden(&dir), 0, "{}", error.msg);
        let now = ["a", "b", "c", "x"].map(|name| text(&dir.path().join(name)));
        assert_eq!(now, left);
    }
}

// On a mount without hard links the look at a name and the rename are two steps, and somebody takes the name in between.
#[test]
fn after_a_failure_no_name_is_taken_that_could_be_somebody_elses() {
    let dir = TestDir::new("undo-staged-linkless");
    let entry = renamed(&dir, &["b", "a"]);
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let server = fake::serve(Some(libc::EOPNOTSUPP), 0, false);
    server.0.take_late(&a);
    let (_, error) = undo_with(&entry, 2, || std::fs::write(&b, "theirs").unwrap());
    drop(server);
    assert_eq!(text(&b), "theirs");
    assert!(!a.exists() || text(&a) == "other");
    assert_eq!(hidden(&dir), 2);
    for place in staged(&entry) {
        assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
    }
}

#[test]
fn a_folder_only_goes_to_a_name_that_is_free() {
    let dir = TestDir::new("undo-staged-folder");
    let (from, to) = (dir.dir("from"), dir.dir("to"));
    dir.file("from/in", "text");
    let item = look(&from, "").unwrap();
    let _server = fake::serve(Some(libc::EOPNOTSUPP), 0, false);
    let batch = RenameBatch::default();
    let theirs = look(&to, "").unwrap();
    assert!(!rename_to_free(&batch, &from, &to, &item).unwrap());
    assert!(theirs.same_item(&look(&to, "").unwrap()) && from.join("in").exists());
    std::fs::remove_dir(&to).unwrap();
    assert!(rename_to_free(&batch, &from, &to, &item).unwrap());
    assert!(!from.exists() && text(&to.join("in")) == "text");
}

// With two names for three files one of them has to wait, and the message says where it is.
#[test]
fn a_file_without_a_free_name_is_named() {
    let dir = TestDir::new("undo-staged-full");
    let entry = renamed(&dir, &["b", "a"]);
    let a = dir.path().join("a");
    let (_, error) = undo_with(&entry, 2, || std::fs::write(&a, "theirs").unwrap());
    assert_eq!((text(&a), text(&dir.path().join("b"))), ("theirs".into(), "b".into()));
    let place = &staged(&entry)[0];
    assert_eq!((text(place), hidden(&dir)), ("a".into(), 1));
    assert!(error.msg.contains(&place.display().to_string()), "{}", error.msg);
}
