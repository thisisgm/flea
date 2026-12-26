use super::*;
use crate::backend::bulkrename;
use crate::backend::renamecompat::batch::fake;
use crate::backend::testdir::TestDir;
use std::path::PathBuf;

#[path = "undo_staged_handles_tests.rs"]
mod handles_tests;

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn texts<const N: usize>(dir: &TestDir, names: [&str; N]) -> [String; N] {
    names.map(|name| text(&dir.path().join(name)))
}

// Files named a, b, c, ... that hold their own first name, renamed in one go.
fn renamed(dir: &TestDir, names: &[&str]) -> Entry {
    let paths = ["a", "b", "c", "d"][..names.len()].iter().map(|n| dir.file(n, n).display().to_string()).collect();
    let (steps, result) = bulkrename::bulk_work_for_test(paths, names.iter().map(|n| n.to_string()).collect());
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
    std::fs::read_dir(dir.path()).unwrap().filter(|item| temporary(&item.as_ref().unwrap().path())).count()
}

// The Undo that people run, and how many moves it made before it stopped.
fn undo(entry: &Entry) -> (usize, Result<(), FleaError>) {
    let out = super::super::run_undo_pass(&mut crate::backend::undo::Journal::new(), entry, "", false);
    (out.changes.len(), out.result)
}

#[test]
fn a_missing_or_replaced_file_stops_the_undo_before_anything_moves() {
    for replace in [false, true] {
        let dir = TestDir::new("undo-staged-first");
        let entry = renamed(&dir, &["b", "a"]);
        std::fs::rename(dir.path().join("b"), dir.path().join("away")).unwrap();
        if replace {
            dir.file("b", "theirs");
        }
        let (moves, result) = undo(&entry);
        let error = result.unwrap_err();
        assert_eq!((moves, hidden(&dir), error.msg.contains('\n')), (0, 0, false));
        assert_eq!(texts(&dir, ["a", "b", "away"]), ["b", if replace { "theirs" } else { "" }, "a"]);
        assert_eq!(error.path, dir.path().join("b").display().to_string());
    }
}

// a, b became b, c, so a is free now. Somebody takes it, or one of the hidden names, also with a link that leads nowhere.
#[test]
fn a_taken_name_stops_the_undo_before_anything_moves() {
    for (hidden_name, link) in [(false, false), (true, false), (false, true)] {
        let dir = TestDir::new("undo-staged-taken");
        let entry = renamed(&dir, &["b", "c"]);
        let taken = if hidden_name { staged(&entry)[0].clone() } else { dir.path().join("a") };
        if link {
            std::os::unix::fs::symlink("nowhere", &taken).unwrap();
        } else {
            std::fs::write(&taken, "theirs").unwrap();
        }
        let (moves, result) = undo(&entry);
        let error = result.unwrap_err();
        assert_eq!((moves, error.msg.as_str()), (0, "already exists"));
        assert_eq!(error.path, taken.display().to_string());
        assert_eq!((texts(&dir, ["b", "c"]), text(&taken)), (["a", "b"].map(String::from), if link { "" } else { "theirs" }.into()));
    }
}

// After the look somebody saves a file under an old name. Nobody's file moves, and the message says where ours waits.
#[test]
fn a_late_failure_moves_nothing_back_and_names_the_hidden_file() {
    let dir = TestDir::new("undo-staged-late");
    let entry = renamed(&dir, &["b", "c"]);
    let server = fake::serve(None, 0, false);
    server.0.take_late(&dir.path().join("b"));
    let error = undo(&entry).1.unwrap_err();
    drop(server);
    let place = &staged(&entry)[0];
    assert_eq!((texts(&dir, ["a", "b", "c"]), text(place)), (["a", "other", ""].map(String::from), "b".into()));
    assert_eq!((error.where_.as_str(), error.msg), ("undo", format!("already exists\nfiles may remain under hidden names:\n{}", place.display())));
}

#[test]
fn an_undisturbed_undo_brings_every_name_back() {
    for names in [&["b", "a", "d", "c"][..], &["b", "c", "d", "a"], &["b", "c", "x"]] {
        let dir = TestDir::new("undo-staged-whole");
        let entry = renamed(&dir, names);
        undo(&entry).1.unwrap();
        assert_eq!((texts(&dir, ["a", "b", "c"]), hidden(&dir)), (["a", "b", "c"].map(String::from), 0));
    }
}
