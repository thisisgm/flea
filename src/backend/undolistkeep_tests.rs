// What keeps a list, what takes it away, and what a list that cannot be written or read does.
use super::record::{Open, ID_BYTES};
use super::tests::{copy, lists, names, sources, spelled, window, MANY, MIDDLE};
use super::*;
use crate::backend::collide::Policy;
use crate::backend::testdir::TestDir;
use crate::backend::trashmanifest::Manifest;
use crate::backend::undo::DEPTH;
use std::io::Write;

#[test]
fn a_list_no_history_names_goes_and_one_still_in_hand_stays() {
    let d = TestDir::new("undolist-sweep");
    let paths = sources(&d, "src", MANY);
    d.dir("a");
    d.dir("b");
    let mut journal = window(&d);
    journal.push(copy(&d, &paths, "a", Policy::default(), true));
    let waiting = copy(&d, &paths, "b", Policy::default(), true);
    journal.undo().unwrap();
    let made = |name: &str| Entry {
        op: "mkdir".into(),
        steps: vec![Step::MadeDir {
            path: d.dir(name),
            identity: ItemIdentity::inspect(&d.join(name)).unwrap(),
        }],
    };
    journal.push(made("one"));
    assert_eq!(
        lists(&d),
        2,
        "a copy not yet in the history keeps every list"
    );
    journal.push(waiting);
    assert_eq!(
        lists(&d),
        1,
        "the undone copy's list went once its redo did"
    );
    for n in 0..DEPTH {
        journal.push(made(&format!("more{n}")));
    }
    drop(journal);
    window(&d);
    assert_eq!(
        lists(&d),
        0,
        "a window that opens later takes what the depth cap left"
    );
}

#[test]
fn past_the_cap_the_oldest_list_goes_and_its_undo_says_so() {
    let d = TestDir::new("undolist-cap");
    let paths = sources(&d, "src", MANY);
    d.dir("a");
    d.dir("b");
    let mut journal = window(&d);
    journal.push(copy(&d, &paths, "a", Policy::default(), true));
    std::thread::sleep(std::time::Duration::from_millis(20));
    journal.push(copy(&d, &paths, "b", Policy::default(), true));
    let folder = d.join("history").join(FOLDER);
    let shared = journal.shared.clone().unwrap();
    sweep(&folder, 200_000, || {
        crate::backend::undoshare::live_nonces(&shared)
    });
    assert_eq!(lists(&d), 1);
    journal.undo().unwrap();
    assert!(names(&d, "b").is_empty());
    assert_eq!(
        journal.undo().unwrap_err().msg,
        "That operation was too large to undo."
    );
    assert_eq!(names(&d, "a").len(), MANY);
}

// Feeds a run the steps of a copy one by one, with a chance to break its open list on the way.
fn run_with(d: &TestDir, cap: u64, mut at_step: impl FnMut(usize, &mut Run)) -> Vec<Step> {
    let plain = copy(d, &sources(d, "src", MANY), "dst", Policy::default(), false).steps;
    let mut run = Run::new(Some(d.join("history")), &d.join("dst"), 0);
    run.cap = cap;
    let mut steps = Vec::new();
    for (n, step) in plain.into_iter().enumerate() {
        steps.push(step);
        at_step(n, &mut run);
        run.gather(&mut steps);
    }
    run.finish(&mut steps);
    steps
}

#[test]
fn a_list_that_cannot_be_written_gives_every_step_back() {
    let d = TestDir::new("undolist-full");
    d.dir("dst");
    let steps = run_with(&d, MAX_BYTES, |n, run| {
        if n == MIDDLE {
            let open = run.open.as_mut().unwrap();
            let len = open.manifest.len();
            let torn = OpenOptions::new().append(true).open(&open.path).unwrap();
            (&torn).write_all(&[180, 0, 0, 0, 0, 0, 0, 0, 7]).unwrap();
            open.manifest = Manifest::over(File::open(&open.path).unwrap(), len);
        }
    });
    assert_eq!(steps.len(), MANY, "each file has its own step again");
    let order: Vec<String> = (0..MANY)
        .map(|n| format!("copied \"f{n:04}\" \"f{n:04}\""))
        .collect();
    assert_eq!(spelled(&steps), order);
    assert_eq!(lists(&d), 0);
    let mut journal = window(&d);
    journal.push(Entry {
        op: "copy".into(),
        steps,
    });
    journal.undo().unwrap();
    assert!(names(&d, "dst").is_empty());
}

#[test]
fn a_copy_past_the_cap_alone_is_too_large_to_undo_and_holds_nothing() {
    let d = TestDir::new("undolist-huge");
    d.dir("dst");
    assert_eq!(run_with(&d, 110_000, |_, _| {}), vec![Step::Barrier]);
    assert_eq!(lists(&d), 0);
}

#[test]
fn a_damaged_list_or_a_name_that_leaves_the_folder_removes_nothing() {
    let d = TestDir::new("undolist-damaged");
    d.dir("dst");
    let outside = d.file("victim", "keep");
    for name in ["../victim", ".."] {
        let step = Step::Copied {
            from: outside.clone(),
            to: d.join("dst/x"),
            source: ItemIdentity::inspect(&outside).unwrap(),
            created: ItemIdentity::inspect(&outside).unwrap(),
            manifest: None,
            manifest_nonce: None,
            merge: false,
            rename_fat: false,
        };
        let mut open = Open::create(&d.join("history"), Path::new("/")).unwrap();
        let mut record = open.record(&step);
        record.truncate(2 * ID_BYTES);
        record.extend_from_slice(&(name.len() as u32).to_le_bytes());
        record.extend_from_slice(name.as_bytes());
        open.append(&[record]).unwrap();
        let mut list = List::open(&open.step(&d.join("dst")).unwrap()).unwrap();
        assert!(list.next().is_err(), "{name}");
    }
    assert!(outside.exists());
}

#[test]
fn a_copy_into_a_folder_held_open_lists_it_by_its_shown_name() {
    use crate::backend::menu_actions::Selected;
    use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::channel;
    let d = TestDir::new("undolist-held");
    let paths = sources(&d, "src", MANY);
    let meta = d.dir("dst").metadata().unwrap();
    let shown = Selected::opened(&d.join("dst").to_string_lossy(), (meta.dev(), meta.ino()));
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: Some(shown),
        collision: Policy::default(),
    };
    run_transfer_listed(
        1,
        false,
        paths,
        d.join("dst"),
        AtomicBool::new(false).into(),
        tx,
        checks,
        Some(d.join("history")),
    );
    let entry = rx
        .iter()
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
        })
        .unwrap();
    assert!(
        matches!(&entry.steps[..], [Step::Copied { to, .. }] if *to == d.join("dst")),
        "{:?}",
        entry.steps
    );
    let mut journal = window(&d);
    journal.push(entry);
    assert_eq!(journal.undo().unwrap(), "copy");
    assert!(names(&d, "dst").is_empty());
}

#[test]
fn repeated_undo_and_redo_sweeps_replaced_lists_without_piling_up() {
    let d = TestDir::new("undolist-redo-sweep");
    let paths = sources(&d, "src", MANY);
    d.dir("dst");
    let mut journal = window(&d);
    journal.push(copy(&d, &paths, "dst", Policy::default(), true));
    assert_eq!(lists(&d), 1);
    for round in 0..5 {
        journal.undo().unwrap();
        assert_eq!(lists(&d), 1, "round {round}: undo keeps list live for redo");
        journal.redo(1, &std::sync::atomic::AtomicBool::new(false), &std::sync::mpsc::channel().0).unwrap();
        assert_eq!(lists(&d), 1, "round {round}: redo must sweep replaced list");
    }
}

#[test]
fn oversized_later_run_unparks_earlier_list_so_sweep_stays_unlocked() {
    let d = TestDir::new("undolist-multi-run-overflow");
    d.dir("dst");
    let first = sources(&d, "src1", MANY);
    let second = sources(&d, "src2", MANY);
    let mut steps = Vec::new();
    let mut run = Run::new(Some(d.join("history")), &d.join("dst"), 0);
    run.cap = 110_000;
    for path in &first[..550] {
        let from = PathBuf::from(path);
        let to = d.join("dst").join(from.file_name().unwrap());
        std::fs::copy(&from, &to).unwrap();
        let id = ItemIdentity::inspect(&from).unwrap();
        steps.push(crate::backend::undo::copied(&from, &to, id).unwrap());
        run.gather(&mut steps);
    }
    assert!(steps.iter().any(is_list), "first run must have written a list");
    // A non-plain step closes and parks the first list before a second run overflows the cap.
    let marker = d.dir("dst/non_plain");
    steps.push(Step::Created { path: marker });
    run.gather(&mut steps);
    for path in &second {
        let from = PathBuf::from(path);
        let to = d.join("dst").join(format!("b_{}", from.file_name().unwrap().to_string_lossy()));
        std::fs::copy(&from, &to).unwrap();
        let id = ItemIdentity::inspect(&from).unwrap();
        steps.push(crate::backend::undo::copied(&from, &to, id).unwrap());
        run.gather(&mut steps);
    }
    run.finish(&mut steps);
    assert_eq!(steps, vec![Step::Barrier]);
    assert_eq!(lists(&d), 0);
    // An unrelated orphan list must now be sweepable without blocking on a leaked PARKED lock.
    let orphan = d.join("history/undo-lists/000000000000dead");
    std::fs::write(&orphan, b"orphan").unwrap();
    assert_eq!(lists(&d), 1);
    let _journal = window(&d);
    assert_eq!(lists(&d), 0, "sweep must not stay locked by dropped earlier run");
}

#[test]
fn a_lock_let_go_is_free_while_a_forked_child_still_has_its_descriptor() {
    let d = TestDir::new("undolist-forked-lock");
    let folder = make_folder(&d.join("history")).unwrap();
    let swept = |orphan: &str| {
        std::fs::write(folder.join(orphan), b"orphan").unwrap();
        sweep(&folder, MAX_BYTES, || Some(HashSet::new()));
        lists(&d) == 0
    };
    let held = hold(&folder).unwrap();
    // A duplicate shares the lock exactly as a child does between its fork and its exec.
    let _inherited = held.0.try_clone().unwrap();
    assert!(!swept("1"), "a list in hand keeps the sweep out");
    drop(held);
    assert!(swept("2"), "letting go frees the folder at once");
}
