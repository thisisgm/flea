// A many-file copy holds one undo step, and undoes and redoes as the same copy did with a step for each file.
use super::*;
use crate::backend::collide::tests::{asked, chosen};
use crate::backend::collide::Policy;
use crate::backend::opsreq::{run_transfer_listed, CancelAtGuard, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::error::FleaError;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;

pub(super) const MANY: usize = 700;
pub(super) const MIDDLE: usize = 600;

pub(super) fn window(d: &TestDir) -> Journal {
    let mut journal = Journal::new();
    journal.attach_test_shared(d.join("history"));
    journal
}

pub(super) fn sources(d: &TestDir, name: &str, files: usize) -> Vec<String> {
    d.dir(name);
    (0..files)
        .map(|n| {
            d.file(&format!("{name}/f{n:04}"), &format!("body {n}"))
                .to_string_lossy()
                .into()
        })
        .collect()
}

// Runs one copy as the job does; `listed` false is the step for each file every copy had before lists.
pub(super) fn copy(
    d: &TestDir,
    paths: &[String],
    dest: &str,
    policy: Policy,
    listed: bool,
) -> Entry {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: policy,
    };
    run_transfer_listed(
        1,
        false,
        paths.to_vec(),
        d.join(dest),
        AtomicBool::new(false).into(),
        tx,
        checks,
        listed.then(|| d.join("history")),
    );
    rx.iter()
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
        })
        .unwrap()
}

fn redo(journal: &mut Journal) -> Result<String, FleaError> {
    journal.redo(1, &AtomicBool::new(false), &channel().0)
}

pub(super) fn names(d: &TestDir, dir: &str) -> BTreeSet<String> {
    std::fs::read_dir(d.join(dir))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

pub(super) fn lists(d: &TestDir) -> usize {
    lists_in(&d.join("history").join(FOLDER), true).len()
}

// Every step with its lists read out, as the kind and the two names it carries.
pub(super) fn spelled(steps: &[Step]) -> Vec<String> {
    let one = |step: &Step| match step {
        Step::Copied { from, to, .. } => format!(
            "copied {:?} {:?}",
            from.file_name().unwrap(),
            to.file_name().unwrap()
        ),
        Step::Trashed(entry) => format!("trashed {:?}", entry.original.file_name().unwrap()),
        other => format!("{other:?}"),
    };
    let mut out = Vec::new();
    for step in steps {
        if !is_list(step) {
            out.push(one(step));
            continue;
        }
        let mut files = List::open(step).unwrap();
        let before = out.len();
        while let Some(file) = files.next().unwrap() {
            out.push(one(&file));
        }
        assert_eq!(
            out.len() - before,
            files.count,
            "the list says how many files it holds"
        );
    }
    out
}

#[test]
fn a_copy_of_many_files_holds_one_undo_step() {
    let d = TestDir::new("undolist-one");
    let paths = sources(&d, "src", MANY);
    d.dir("dst");
    d.dir("other");
    let entry = copy(&d, &paths, "dst", Policy::default(), true);
    assert_eq!(
        entry.steps.len(),
        1,
        "{MANY} copied files hold one undo step"
    );
    assert_eq!(
        spelled(&entry.steps).len(),
        MANY,
        "and it still names every file"
    );
    let few = copy(
        &d,
        &sources(&d, "few", AT_LEAST - 1),
        "other",
        Policy::default(),
        true,
    );
    assert_eq!(
        few.steps.len(),
        AT_LEAST - 1,
        "a smaller copy keeps a step for each file"
    );
}

#[test]
fn another_window_and_a_later_one_undo_and_redo_a_listed_copy() {
    let d = TestDir::new("undolist-window");
    let paths = sources(&d, "src", MANY);
    d.dir("dst");
    d.file("dst/mine", "mine");
    let entry = copy(&d, &paths, "dst", Policy::default(), true);
    let mut first = window(&d);
    first.push(entry);
    let all = names(&d, "dst");
    drop(first);
    let (mut second, mut third) = (window(&d), window(&d));
    assert_eq!(second.undo().unwrap(), "copy");
    assert_eq!(
        names(&d, "dst"),
        BTreeSet::from(["mine".to_string()]),
        "undo takes the copies and nothing else"
    );
    assert_eq!(
        third.redo_info().unwrap(),
        ("copy".to_string(), MANY),
        "redo still announces every file"
    );
    assert_eq!(redo(&mut third).unwrap(), "copy");
    assert_eq!(names(&d, "dst"), all);
    assert_eq!(
        std::fs::read_to_string(d.join("dst/f0650")).unwrap(),
        "body 650"
    );
    assert_eq!(second.undo().unwrap(), "copy");
    assert_eq!(names(&d, "dst").len(), 1);
}

// The same change after the same copy, once listed and once with a step for each file: the same files stay and the same words are said.
#[test]
fn a_file_changed_replaced_or_removed_since_stops_undo_where_its_own_step_did() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 5] = [
        ("edited", |at| std::fs::write(at, "edited since").unwrap()),
        ("replaced", |at| {
            std::fs::write(at.with_extension("new"), "body 300").unwrap();
            std::fs::rename(at.with_extension("new"), at).unwrap();
        }),
        ("removed", |at| std::fs::remove_file(at).unwrap()),
        ("chmod", |at| {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o600)).unwrap()
        }),
        ("folder", |at| {
            std::fs::remove_file(at).unwrap();
            std::fs::create_dir(at).unwrap();
        }),
    ];
    for (what, change) in changes {
        let ran = [true, false].map(|listed| {
            let d = TestDir::new("undolist-changed");
            let paths = sources(&d, "src", MANY);
            d.dir("dst");
            let mut journal = window(&d);
            journal.push(copy(&d, &paths, "dst", Policy::default(), listed));
            std::thread::sleep(std::time::Duration::from_millis(5));
            change(&d.join("dst/f0300"));
            let error = journal.undo().unwrap_err();
            assert!(
                journal.redo_info().is_err(),
                "{what}: a refused undo arms no redo"
            );
            (
                error.msg,
                error.where_,
                error.path.replace(&*d.path().to_string_lossy(), ""),
                names(&d, "dst"),
            )
        });
        assert_eq!(ran[0], ran[1], "{what}");
        assert_eq!(
            ran[0].3.len(),
            if what == "removed" { 300 } else { 301 },
            "{what}: the newer copies went"
        );
    }
}

#[test]
fn existing_targets_a_failing_source_and_a_cancel_journal_what_single_steps_did() {
    for what in ["skip", "keep", "refuse"] {
        for cancelled in [false, true] {
            let ran = [true, false].map(|listed| {
                let d = TestDir::new("undolist-mixed");
                let mut paths = sources(&d, "src", MANY);
                d.dir("dst");
                for n in [3, 550, 640] {
                    d.file(&format!("dst/f{n:04}"), "already here");
                }
                paths[560] = d.join("src/never").to_string_lossy().into();
                let before = names(&d, "dst");
                let _cancel = cancelled.then(|| CancelAtGuard::hold(MIDDLE));
                let named: Vec<&Path> = paths.iter().map(Path::new).collect();
                let policy = chosen(what, asked(7, &named, &d.join("dst")), &d.join("dst"));
                let entry = copy(&d, &paths, "dst", policy, listed);
                let steps = spelled(&entry.steps);
                assert_eq!(
                    entry.steps.len() < 10,
                    listed,
                    "{what}: a listed copy holds few steps, not {}",
                    entry.steps.len()
                );
                let landed = names(&d, "dst");
                let mut journal = window(&d);
                journal.push(entry);
                journal.undo().unwrap();
                assert_eq!(
                    names(&d, "dst"),
                    before,
                    "{what}: undo leaves what was there before"
                );
                (steps, landed)
            });
            assert_eq!(ran[0], ran[1], "{what}, cancelled {cancelled}");
        }
    }
}

#[test]
fn a_rename_taken_back_leaves_the_listed_copy_undoable() {
    let d = TestDir::new("undolist-rename");
    let paths = sources(&d, "src", MANY);
    d.dir("dst");
    let mut journal = window(&d);
    journal.push(copy(&d, &paths, "dst", Policy::default(), true));
    let (from, to) = (d.join("dst/f0400"), d.join("dst/renamed"));
    let before = ItemIdentity::inspect(&from).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    std::fs::rename(&from, &to).unwrap();
    let mut other = window(&d);
    other.push(Entry {
        op: "rename".into(),
        steps: vec![crate::backend::undo::moved(&from, &to, before).unwrap()],
    });
    other.undo().unwrap();
    assert_eq!(
        journal.undo().unwrap(),
        "copy",
        "the list followed the file through both renames"
    );
    assert!(names(&d, "dst").is_empty());
}

// The second copy's sources are the first one's results, which a redo makes anew.
#[test]
fn copies_of_copies_redo_in_a_row() {
    let d = TestDir::new("undolist-chain");
    let paths = sources(&d, "src", MANY);
    d.dir("a");
    d.dir("b");
    let mut journal = window(&d);
    journal.push(copy(&d, &paths, "a", Policy::default(), true));
    let again: Vec<String> = paths
        .iter()
        .map(|path| path.replace("/src/", "/a/"))
        .collect();
    journal.push(copy(&d, &again, "b", Policy::default(), true));
    journal.undo().unwrap();
    journal.undo().unwrap();
    assert!(names(&d, "a").is_empty() && names(&d, "b").is_empty());
    redo(&mut journal).unwrap();
    redo(&mut journal).unwrap();
    assert_eq!((names(&d, "a").len(), names(&d, "b").len()), (MANY, MANY));
}

#[test]
fn a_redo_refuses_a_changed_source_or_a_taken_name_before_it_copies() {
    for taken in [true, false] {
        let d = TestDir::new("undolist-redo-refused");
        let paths = sources(&d, "src", MANY);
        d.dir("dst");
        let mut journal = window(&d);
        journal.push(copy(&d, &paths, "dst", Policy::default(), true));
        journal.undo().unwrap();
        std::fs::write(
            d.join(if taken { "dst/f0690" } else { "src/f0690" }),
            "someone else's",
        )
        .unwrap();
        assert_eq!(redo(&mut journal).unwrap_err().where_, "redo");
        assert_eq!(
            names(&d, "dst").len(),
            usize::from(taken),
            "nothing was copied"
        );
    }
}
#[test]
fn redo_preserves_rename_fat_on_a_listed_copy() {
    use crate::backend::{fatnames::mark_step, undoshare};
    let d = TestDir::new("undolist-rename-fat");
    let paths = sources(&d, "src", MANY);
    d.dir("dst");
    let mut entry = copy(&d, &paths, "dst", Policy::default(), true);
    assert!(entry.steps.iter().any(is_list));
    entry.steps.iter_mut().for_each(mark_step);
    let mut journal = window(&d);
    journal.push(entry);
    journal.undo().unwrap();
    redo(&mut journal).unwrap();
    let shared = undoshare::Shared::at(d.join("history")).unwrap();
    let (stored, _) = undoshare::claim_undo(&shared).unwrap().unwrap();
    let kept = |s: &Step| {
        is_list(s)
            && matches!(
                s,
                Step::Copied {
                    rename_fat: true,
                    ..
                }
            )
    };
    assert!(stored.steps.iter().any(kept));
}
