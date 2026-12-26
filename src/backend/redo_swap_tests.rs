// Bulk rename swap, cycle, chain, refusal and restart tests for redo.
use super::*;
use crate::backend::{bulkrename, ops, opsdispatch::Ops, testdir::TestDir, undo::Journal};
use std::sync::mpsc::channel;

fn redo(journal: &mut Journal) -> Result<String, FleaError> {
    let (tx, _rx) = channel();
    journal.redo(1, &AtomicBool::new(false), &tx)
}

fn bulk(journal: &mut Journal, paths: &[PathBuf], names: &[&str]) {
    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    std::mem::swap(&mut *ops.journal, journal);
    let mut out = Vec::new();
    let ps: Vec<String> = paths.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let ns: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    bulkrename::do_bulkrename(&mut out, &mut ops, ps, ns);
    let line = String::from_utf8(out).unwrap();
    assert!(line.contains(r#""t":"bulkrenamed""#), "unexpected reply: {line}");
    std::mem::swap(&mut *ops.journal, journal);
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

// Before Linux 6.13 ctime ticks every few milliseconds, so repeat until the filesystem records it.
fn rewrite_until_recorded(path: &Path, payload: &str) {
    const TRIES: u32 = 1_000_000;
    let before = ItemIdentity::inspect(path).unwrap();
    for _ in 0..TRIES {
        std::fs::write(path, payload).unwrap();
        if !before.unchanged_for_move(&ItemIdentity::inspect(path).unwrap()) {
            return;
        }
    }
    panic!("{} kept its ctime across {} rewrites", path.display(), TRIES);
}

#[test]
fn swap_undo_and_redo_succeeds_twice() {
    let dir = TestDir::new("redo-bulk-swap");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
    for _ in 0..2 {
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
    }
    assert_eq!(redo(&mut journal).unwrap_err().msg, "there is nothing to redo");
}

#[test]
fn plain_cycle_and_chains_undo_and_redo_twice() {
    let dir = TestDir::new("redo-bulk-shapes");
    let mut journal = Journal::new();

    // Plain non-overlapping batch.
    let p1 = dir.file("p1", "1");
    let p2 = dir.file("p2", "2");
    bulk(&mut journal, &[p1.clone(), p2.clone()], &["q1", "q2"]);
    for _ in 0..2 {
        journal.undo().unwrap();
        assert_eq!((read(&p1), read(&p2)), ("1".into(), "2".into()));
        redo(&mut journal).unwrap();
        assert_eq!((read(&dir.join("q1")), read(&dir.join("q2"))), ("1".into(), "2".into()));
    }

    // Cycle of three: c1 -> c2 -> c3 -> c1.
    let c1 = dir.file("c1", "one");
    let c2 = dir.file("c2", "two");
    let c3 = dir.file("c3", "three");
    bulk(&mut journal, &[c1.clone(), c2.clone(), c3.clone()], &["c2", "c3", "c1"]);
    for _ in 0..2 {
        journal.undo().unwrap();
        assert_eq!((read(&c1), read(&c2), read(&c3)), ("one".into(), "two".into(), "three".into()));
        redo(&mut journal).unwrap();
        assert_eq!((read(&c1), read(&c2), read(&c3)), ("three".into(), "one".into(), "two".into()));
    }

    // Chain (mover first, then occupant first): m1 -> m2 -> m3.
    let m1 = dir.file("m1", "first");
    let m2 = dir.file("m2", "second");
    bulk(&mut journal, &[m1.clone(), m2.clone()], &["m2", "m3"]);
    for _ in 0..2 {
        journal.undo().unwrap();
        assert_eq!((read(&m1), read(&m2)), ("first".into(), "second".into()));
        assert!(!dir.join("m3").exists());
        redo(&mut journal).unwrap();
        assert!(!m1.exists());
        assert_eq!((read(&m2), read(&dir.join("m3"))), ("first".into(), "second".into()));
    }
    let o1 = dir.file("o1", "first");
    let o2 = dir.file("o2", "second");
    bulk(&mut journal, &[o2.clone(), o1.clone()], &["o3", "o2"]);
    for _ in 0..2 {
        journal.undo().unwrap();
        assert_eq!((read(&o1), read(&o2)), ("first".into(), "second".into()));
        redo(&mut journal).unwrap();
        assert_eq!((read(&o2), read(&dir.join("o3"))), ("first".into(), "second".into()));
    }
}

#[test]
fn thousand_file_cycle_undoes_and_redoes_twice() {
    let dir = TestDir::new("redo-bulk-1k");
    const N: usize = 1_000;
    let paths: Vec<PathBuf> = (0..N).map(|i| dir.file(&format!("f{i:04}"), &format!("v{i}"))).collect();
    let names: Vec<String> = (0..N).map(|i| format!("f{:04}", (i + 1) % N)).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut journal = Journal::new();
    bulk(&mut journal, &paths, &refs);
    for _ in 0..2 {
        journal.undo().unwrap();
        assert_eq!(read(&paths[0]), "v0");
        assert_eq!(read(&paths[N - 1]), format!("v{}", N - 1));
        redo(&mut journal).unwrap();
        assert_eq!(read(&paths[0]), format!("v{}", N - 1));
        assert_eq!(read(&paths[1]), "v0");
        assert_eq!(read(&paths[N - 1]), format!("v{}", N - 2));
    }
}

#[test]
fn changed_missing_or_colliding_item_refuses_before_anything_moves() {
    // Modified file between undo and redo leaves both names untouched.
    let dir = TestDir::new("redo-bulk-changed");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    journal.undo().unwrap();
    rewrite_until_recorded(&b, "edited");
    assert!(redo(&mut journal).unwrap_err().msg.contains("changed"));
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "edited".into()));

    // Missing file between undo and redo leaves the remaining file untouched.
    let dir = TestDir::new("redo-bulk-missing");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    journal.undo().unwrap();
    std::fs::remove_file(&b).unwrap();
    assert!(redo(&mut journal).is_err());
    assert_eq!(read(&a), "aaa");
    assert!(!b.exists());

    // Foreign destination created in a chain refuses before moving anything.
    let dir = TestDir::new("redo-bulk-collision");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "c"]);
    journal.undo().unwrap();
    let c = dir.file("c", "foreign");
    assert!(redo(&mut journal).unwrap_err().msg.contains("already there"));
    assert_eq!((read(&a), read(&b), read(&c)), ("aaa".into(), "bbb".into(), "foreign".into()));

    // Unstaged Step::Moved with no recorded input refuses rather than moving unverified data.
    let dir = TestDir::new("redo-bulk-null-input");
    let src = dir.file("src", "keep");
    let dst = dir.join("dst");
    let id = ItemIdentity::inspect(&src).unwrap();
    let replay = Replay::from_steps(
        "bulkrename".into(),
        vec![(Step::Moved { from: src.clone(), to: dst.clone(), before: id.clone(), after: id, rename_fat: false }, None, Some((dir.path().to_path_buf(), ItemIdentity::inspect(dir.path()).unwrap())), None)],
    );
    let (tx, _rx) = channel();
    let ran = replay.run(1, &AtomicBool::new(false), &tx);
    assert!(ran.result.unwrap_err().msg.contains("changed"));
    assert_eq!(read(&src), "keep");
    assert!(!dst.exists());

    // Foreign file occupying a staged temp name refuses before moving anything.
    let dir = TestDir::new("redo-bulk-temp-collision");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let temp = dir.join(".flea-bulk-legacy-0-1");
    let id_a = ItemIdentity::inspect(&a).unwrap();
    let id_b = ItemIdentity::inspect(&b).unwrap();
    let entry = Entry {
        op: "bulkrename".into(),
        steps: vec![
            Step::Moved { from: a.clone(), to: temp.clone(), before: id_a.clone(), after: id_a.clone(), rename_fat: false },
            Step::Moved { from: b.clone(), to: a.clone(), before: id_b.clone(), after: id_b, rename_fat: false },
            Step::Moved { from: temp.clone(), to: b.clone(), before: id_a.clone(), after: id_a, rename_fat: false },
        ],
    };
    let replay = Replay::capture(entry, Vec::new()).unwrap().unwrap();
    dir.file(".flea-bulk-legacy-0-1", "foreign");
    let (tx, _rx) = channel();
    assert!(replay.run(1, &AtomicBool::new(false), &tx).result.unwrap_err().msg.contains("already there"));
    assert_eq!((read(&a), read(&b), read(&temp)), ("aaa".into(), "bbb".into(), "foreign".into()));
}

#[test]
fn shared_journal_survives_restart_between_bulkrename_undo_and_redo() {
    use std::os::unix::fs::DirBuilderExt;
    let dir = TestDir::new("redo-bulk-restart");
    let runtime = dir.join("runtime");
    std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
    let open = || {
        let mut journal = Journal::new();
        journal.attach_test_shared(runtime.clone());
        journal
    };
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut j1 = open();
    bulk(&mut j1, &[a.clone(), b.clone()], &["b", "a"]);
    drop(j1);
    let mut j2 = open();
    assert_eq!(j2.undo().unwrap(), "bulkrename");
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
    drop(j2);
    let mut j3 = open();
    assert_eq!(redo(&mut j3).unwrap(), "bulkrename");
    assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
    drop(j3);
    let mut j4 = open();
    assert_eq!(j4.undo().unwrap(), "bulkrename");
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
    assert_eq!(redo(&mut j4).unwrap(), "bulkrename");
    assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
}

#[test]
fn older_entry_is_rebased_across_swapped_redo() {
    let dir = TestDir::new("redo-bulk-rebase");
    let orig = dir.file("orig", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    let (a, steps) = ops::rename(&orig, "a").unwrap();
    journal.push(Entry { op: "rename".into(), steps });
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    journal.undo().unwrap();
    redo(&mut journal).unwrap();
    journal.undo().unwrap();
    // If redo rebased the older rename through both temp and final moves, undoing it restores orig.
    assert_eq!(journal.undo().unwrap(), "rename");
    assert_eq!((read(&orig), read(&b)), ("aaa".into(), "bbb".into()));
    assert!(!a.exists());
}

// The rename stopped with four files under temporary names, and somebody took one of the old names.
#[test]
fn undo_of_an_interrupted_swap_brings_back_every_file_it_can() {
    let dir = TestDir::new("undo-bulk-interrupted");
    let paths = ["a", "b", "c", "d"].map(|name| dir.file(name, name));
    let (mut steps, result) = bulkrename::bulk_work_for_test(
        paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        ["b", "a", "d", "c"].map(String::from).to_vec(),
    );
    result.unwrap();
    for step in steps.split_off(4).iter().rev() {
        let Step::Moved { from, to, .. } = step else {
            panic!("expected a move");
        };
        std::fs::rename(to, from).unwrap();
    }
    std::fs::write(&paths[1], "theirs").unwrap();
    let mut journal = Journal::new();
    journal.push(Entry { op: "bulkrename".into(), steps });

    assert_eq!(journal.undo().unwrap_err().path, paths[1].to_string_lossy());
    assert_eq!((read(&paths[2]), read(&paths[3])), ("c".into(), "d".into()));
    assert_eq!(read(&paths[1]), "theirs");
}

#[test]
fn bulk_undo_rolls_back_a_stage_when_the_next_temp_is_occupied() {
    let dir = TestDir::new("undo-bulk-collision");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let (steps, result) = bulkrename::bulk_work_for_test(
        [a.clone(), b.clone()].iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        vec!["b".into(), "a".into()],
    );
    result.unwrap();
    let Step::Moved { to: temp, .. } = &steps[0] else {
        panic!("expected the first stage");
    };
    let temp = temp.clone();
    std::fs::write(&temp, "theirs").unwrap();
    let mut journal = Journal::new();
    journal.push(Entry { op: "bulkrename".into(), steps });

    let error = journal.undo().unwrap_err();
    assert_eq!(error.path, temp.to_string_lossy());
    assert_eq!((read(&a), read(&b), read(&temp)), ("bbb".into(), "aaa".into(), "theirs".into()));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4);
}
