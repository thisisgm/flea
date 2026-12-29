// Regression tests for hard-linked batches, deterministic cancel rollback, and partial-redo refusal.
use super::*;
use crate::backend::{bulkrename, iomount, ops, opsdispatch::Ops, testdir::TestDir, undo::Journal};
use std::os::unix::fs::MetadataExt;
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

fn bulk_temps(dir: &Path) -> Vec<String> {
    let mut temps: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(bulkrename::TEMP_PREFIX))
        .collect();
    temps.sort();
    temps
}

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
fn hard_linked_chain_rotation_swap_and_plain_batch_redo_twice() {
    // Hard-linked chain: a and b share an inode; a -> b, b -> c.
    let dir = TestDir::new("redo-hl-chain");
    let a = dir.file("a", "shared");
    let b = dir.join("b");
    std::fs::hard_link(&a, &b).unwrap();
    let ino = a.symlink_metadata().unwrap().ino();
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "c"]);
    for _ in 0..2 {
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("shared".into(), "shared".into()));
        assert!(!dir.join("c").exists());
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert!(!a.exists());
        assert_eq!(read(&b), "shared");
        assert_eq!(read(&dir.join("c")), "shared");
        assert_eq!(b.symlink_metadata().unwrap().ino(), ino);
        assert_eq!(dir.join("c").symlink_metadata().unwrap().ino(), ino);
        assert!(bulk_temps(dir.path()).is_empty());
    }

    // 3-way rotation where a and c are hard links and b is independent.
    let dir = TestDir::new("redo-hl-rot");
    let a = dir.file("a", "linked");
    let b = dir.file("b", "other");
    let c = dir.join("c");
    std::fs::hard_link(&a, &c).unwrap();
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone(), c.clone()], &["b", "c", "a"]);
    for _ in 0..2 {
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b), read(&c)), ("linked".into(), "other".into(), "linked".into()));
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b), read(&c)), ("linked".into(), "linked".into(), "other".into()));
        assert!(bulk_temps(dir.path()).is_empty());
    }

    // Hard-linked swap (a <-> b) and plain batch (p1 -> q1, p2 -> q2).
    let dir = TestDir::new("redo-hl-swap-plain");
    let a = dir.file("a", "same");
    let b = dir.join("b");
    std::fs::hard_link(&a, &b).unwrap();
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    for _ in 0..2 {
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("same".into(), "same".into()));
        assert!(bulk_temps(dir.path()).is_empty());
    }
    let p1 = dir.file("p1", "plain");
    let p2 = dir.join("p2");
    std::fs::hard_link(&p1, &p2).unwrap();
    bulk(&mut journal, &[p1.clone(), p2.clone()], &["q1", "q2"]);
    for _ in 0..2 {
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert_eq!((read(&dir.join("q1")), read(&dir.join("q2"))), ("plain".into(), "plain".into()));
        assert!(bulk_temps(dir.path()).is_empty());
    }
}

#[test]
fn hard_link_edited_mid_redo_refuses_and_rolls_back_staged() {
    let dir = TestDir::new("redo-hl-edit-mid");
    let a = dir.file("a", "orig");
    let b = dir.join("b");
    std::fs::hard_link(&a, &b).unwrap();
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "c"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    // After step 0 stages b -> .flea-bulk-*, externally edit a so step 1 must refuse and roll step 0 back.
    let a_edit = a.clone();
    let _guard = preflight::on_after_step(move |index, _| {
        if index == 0 {
            rewrite_until_recorded(&a_edit, "edited");
        }
    });
    let err = redo(&mut journal).unwrap_err();
    assert!(err.msg.contains("changed"), "unexpected err: {}", err.msg);
    assert!(bulk_temps(dir.path()).is_empty(), "temps leaked: {:?}", bulk_temps(dir.path()));
    assert_eq!((read(&a), read(&b)), ("edited".into(), "edited".into()));
    assert!(!dir.join("c").exists());
}

#[test]
fn cancel_mid_rotation_rolls_back_staging_and_final_phases_cleanly() {
    // Cancel during staging (after step 1 of a 4-file rotation: 2 parked under .flea-bulk-*).
    let dir = TestDir::new("redo-cancel-stage");
    let orig = dir.file("orig", "v0");
    let mut journal = Journal::new();
    let (r0, steps) = ops::rename(&orig, "r0").unwrap();
    journal.push(Entry { op: "rename".into(), steps });
    let r1 = dir.file("r1", "v1");
    let r2 = dir.file("r2", "v2");
    let r3 = dir.file("r3", "v3");
    let paths = [r0.clone(), r1.clone(), r2.clone(), r3.clone()];
    bulk(&mut journal, &paths, &["r1", "r2", "r3", "r0"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    {
        let _guard = preflight::on_after_step(|index, cancel| {
            if index == 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        let err = redo(&mut journal).unwrap_err();
        assert_eq!(err.msg, "redo cancelled");
    }
    assert!(bulk_temps(dir.path()).is_empty(), "temps leaked: {:?}", bulk_temps(dir.path()));
    assert_eq!((read(&r0), read(&r1), read(&r2), read(&r3)), ("v0".into(), "v1".into(), "v2".into(), "v3".into()));
    // No partial bulkrename was pushed, and the older rename stays rebased and undoable.
    assert_eq!(redo(&mut journal).unwrap_err().msg, "there is nothing to redo");
    assert_eq!(journal.undo().unwrap(), "rename");
    assert_eq!(read(&orig), "v0");
    assert!(!r0.exists());

    // Cancel during final placement (after step 5 of an 8-step rotation: 2 placed, 2 still staged).
    let dir = TestDir::new("redo-cancel-final");
    let f0 = dir.file("f0", "v0");
    let f1 = dir.file("f1", "v1");
    let f2 = dir.file("f2", "v2");
    let f3 = dir.file("f3", "v3");
    let mut journal = Journal::new();
    bulk(&mut journal, &[f0.clone(), f1.clone(), f2.clone(), f3.clone()], &["f1", "f2", "f3", "f0"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    {
        let _guard = preflight::on_after_step(|index, cancel| {
            if index == 5 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        let err = redo(&mut journal).unwrap_err();
        assert_eq!(err.msg, "redo cancelled");
    }
    assert!(bulk_temps(dir.path()).is_empty(), "temps leaked: {:?}", bulk_temps(dir.path()));
    assert_eq!((read(&f0), read(&f1), read(&f2), read(&f3)), ("v0".into(), "v1".into(), "v2".into(), "v3".into()));
    assert_eq!(redo(&mut journal).unwrap_err().msg, "there is nothing to redo");
}

#[test]
fn failed_rollback_reports_stranded_names_and_refuses_partial_redo() {
    let dir = TestDir::new("redo-cancel-stuck");
    let a = dir.file("a", "aaa");
    let b = dir.file("b", "bbb");
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    // After step 0 moves a -> temp, cancel and plant a foreign file at a so rollback cannot overwrite it.
    let blocker = a.clone();
    let err = {
        let _guard = preflight::on_after_step(move |index, cancel| {
            if index == 0 {
                std::fs::write(&blocker, "foreign").unwrap();
                cancel.store(true, Ordering::Relaxed);
            }
        });
        redo(&mut journal).unwrap_err()
    };
    let temps = bulk_temps(dir.path());
    assert_eq!(temps.len(), 1, "expected 1 stranded temp, got {:?}", temps);
    assert!(err.msg.contains("redo cancelled"), "missing cancel reason: {}", err.msg);
    assert!(err.msg.contains("could not restore staged items"), "missing rollback failure: {}", err.msg);
    assert!(err.msg.contains(&temps[0]), "missing stranded temp name: {}", err.msg);
    assert!(err.msg.contains("Undo restores them."), "missing undo guidance: {}", err.msg);

    // Clearing the foreign blocker lets undo restore a, and redo refuses to replay the partial staging entry.
    std::fs::remove_file(&a).unwrap();
    assert_eq!(journal.undo().unwrap(), "bulkrename");
    assert!(bulk_temps(dir.path()).is_empty());
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
    assert_eq!(redo(&mut journal).unwrap_err().msg, "this operation cannot be redone");
    assert!(bulk_temps(dir.path()).is_empty());
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
}

// The mount answers again once this is emptied.
type Stall = std::rc::Rc<std::cell::RefCell<Option<iomount::StuckGuard>>>;
type Hooks = (preflight::HookGuard, Option<preflight::HookGuard>);

// Sample call: read_fails_after(2, true, dir) fails the post-rename read and stalls the mount between step 2's rename
// and its identity read for that one step; false leaves the mount stalled until the test empties the Stall.
fn read_fails_after(at: usize, once: bool, dir: &Path) -> (Stall, Hooks) {
    let mount = iomount::mount_key(dir, &iomount::mountinfo().unwrap());
    let stall = Stall::default();
    let (held, answered) = (stall.clone(), stall.clone());
    let renamed = preflight::on_after_rename(move |index| {
        if index == at {
            preflight::fail_next_after_read();
            *held.borrow_mut() = Some(iomount::test_hold_stuck(mount.clone()));
        }
    });
    let stepped = once.then(|| preflight::on_after_step(move |_, _| drop(answered.borrow_mut().take())));
    (stall, (renamed, stepped))
}

fn undone_swap(tag: &str) -> (TestDir, PathBuf, PathBuf, Journal) {
    let dir = TestDir::new(tag);
    let (a, b) = (dir.file("a", "aaa"), dir.file("b", "bbb"));
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");
    (dir, a, b, journal)
}

// A swap replays as steps 0 and 1 into staging names, then 2 and 3 into the final ones.
#[test]
fn an_unreadable_identity_after_a_staging_move_never_hides_the_file() {
    for at in [0, 1] {
        // One failed read: the redo stops and puts every file back.
        let (dir, a, b, mut journal) = undone_swap("redo-stage-unread");
        wait_ctime_tick(&dir, &[&a, &b]);
        let (stall, guard) = read_fails_after(at, true, dir.path());
        redo(&mut journal).unwrap_err();
        drop((stall.borrow_mut().take(), guard));
        assert!(bulk_temps(dir.path()).is_empty(), "step {at} hid {:?}", bulk_temps(dir.path()));
        assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));

        // The mount stays stalled, so nothing can be put back: every hidden name is in the message and undo restores it.
        let (dir, a, b, mut journal) = undone_swap("redo-stage-stalled");
        let (stall, guard) = read_fails_after(at, false, dir.path());
        let err = redo(&mut journal).unwrap_err();
        drop((stall.borrow_mut().take(), guard));
        let temps = bulk_temps(dir.path());
        assert_eq!(temps.len(), at + 1, "{temps:?}");
        for temp in &temps {
            assert!(err.msg.contains(temp), "{temp} is hidden and unnamed: {}", err.msg);
        }
        assert!(err.msg.contains("Undo restores them."), "{}", err.msg);
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert!(bulk_temps(dir.path()).is_empty());
        assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
    }
}

#[test]
fn an_unreadable_identity_after_a_final_move_keeps_the_step() {
    for at in [2, 3] {
        // One failed read: the rename landed, so the redo finishes and its undo and next redo still work.
        let (dir, a, b, mut journal) = undone_swap("redo-final-unread");
        let (_stall, guard) = read_fails_after(at, true, dir.path());
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename", "step {at}");
        drop(guard);
        assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
        assert_eq!(journal.undo().unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
        assert_eq!(redo(&mut journal).unwrap(), "bulkrename");
        assert_eq!((read(&a), read(&b)), ("bbb".into(), "aaa".into()));
        assert!(bulk_temps(dir.path()).is_empty());
    }

    // The mount stays stalled after the first final move: only the name still hidden is reported, and undo restores both.
    let (dir, a, b, mut journal) = undone_swap("redo-final-stalled");
    let (stall, guard) = read_fails_after(2, false, dir.path());
    let err = redo(&mut journal).unwrap_err();
    drop((stall.borrow_mut().take(), guard));
    let temps = bulk_temps(dir.path());
    assert_eq!(temps.len(), 1, "{temps:?}");
    assert!(err.msg.contains(&temps[0]), "{}", err.msg);
    assert_eq!(err.msg.matches(bulkrename::TEMP_PREFIX).count(), 1, "a landed file is named as hidden: {}", err.msg);
    assert_eq!(journal.undo().unwrap(), "bulkrename");
    assert!(bulk_temps(dir.path()).is_empty());
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
}

// Wait until the filesystem's ctime clock advances past every path in `refs` (handles < 6.13 coarse ticks).
fn wait_ctime_tick(dir: &TestDir, refs: &[&Path]) {
    let ctime = |p: &Path| {
        let m = p.symlink_metadata().unwrap();
        (m.ctime(), m.ctime_nsec())
    };
    let baseline = refs.iter().map(|p| ctime(p)).max().unwrap();
    let tick = dir.file(".tick", "a");
    for _ in 0..1000 {
        if ctime(&tick) > baseline {
            std::fs::remove_file(&tick).unwrap();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        std::fs::write(&tick, "b").unwrap();
    }
    let _ = std::fs::remove_file(&tick);
    panic!("filesystem ctime did not advance past {baseline:?}");
}

// The copy of a move across drives remembers the item it landed, so that redo reads nothing back and Undo returns both
// files. A plain rename has to read its item, so its error is returned and the second file stays.
#[test]
fn a_move_that_landed_across_drives_needs_no_second_read() {
    for across in [false, true] {
        landed_unread(across);
    }
}

fn landed_unread(across: bool) {
    struct ExdevGuard;
    impl Drop for ExdevGuard {
        fn drop(&mut self) {
            crate::backend::copyfile::test_force_exdev(false);
        }
    }

    let dir = TestDir::new("redo-exdev-unread");
    let (src, dst) = (dir.join("src"), dir.join("dst"));
    std::fs::create_dir(&src).unwrap();
    std::fs::create_dir(&dst).unwrap();
    let (src_a, src_b) = (src.join("a"), src.join("b"));
    let (dst_a, dst_b) = (dst.join("a"), dst.join("b"));
    std::fs::write(&src_a, "aaa").unwrap();
    std::fs::write(&src_b, "bbb").unwrap();

    let (id_a, id_b) = (ItemIdentity::inspect(&src_a).unwrap(), ItemIdentity::inspect(&src_b).unwrap());
    std::fs::rename(&src_a, &dst_a).unwrap();
    std::fs::rename(&src_b, &dst_b).unwrap();
    let mut journal = Journal::new();
    journal.push(Entry {
        op: "move".into(),
        steps: vec![
            undo::moved(&src_a, &dst_a, id_a).unwrap(),
            undo::moved(&src_b, &dst_b, id_b).unwrap(),
        ],
    });
    assert_eq!(journal.undo().unwrap(), "move");
    assert_eq!((read(&src_a), read(&src_b)), ("aaa".into(), "bbb".into()));
    assert!(!dst_a.exists() && !dst_b.exists());

    crate::backend::copyfile::test_force_exdev(across);
    let exdev = ExdevGuard;
    let (stall, guard) = read_fails_after(1, true, dir.path());
    let redone = redo(&mut journal);
    drop((stall.borrow_mut().take(), guard, exdev));

    assert_eq!(redone.is_ok(), across);
    assert_eq!((read(&dst_a), read(&dst_b)), ("aaa".into(), "bbb".into()));
    assert!(!src_a.exists() && !src_b.exists());
    assert_eq!(journal.undo().unwrap(), "move");
    assert_eq!(read(&src_a), "aaa");
    assert!(!dst_a.exists());
    assert_eq!((src_b.exists(), dst_b.exists()), (across, !across));
    assert_eq!(read(if across { &src_b } else { &dst_b }), "bbb");
}
