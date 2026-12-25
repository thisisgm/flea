// Regression tests for same-folder moves that land with a new inode (sshfs hard-link or copy fallback).
use super::*;
use crate::backend::{
    bulkrename, iomount, opsdispatch::Ops, renamecompat, testdir::TestDir, undo::Journal,
};
use std::cell::Cell;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::sync::mpsc::channel;

struct CopyFallbackGuard;

impl Drop for CopyFallbackGuard {
    fn drop(&mut self) {
        renamecompat::test_force_copy_fallback(false);
        renamecompat::test_force_fallback(false);
    }
}

fn arm_copy_fallback() -> CopyFallbackGuard {
    renamecompat::test_force_fallback(true);
    renamecompat::test_force_copy_fallback(true);
    CopyFallbackGuard
}

fn redo(journal: &mut Journal) -> Result<String, FleaError> {
    let (tx, _rx) = channel();
    journal.redo(1, &AtomicBool::new(false), &tx)
}

fn bulk(journal: &mut Journal, paths: &[PathBuf], names: &[&str]) {
    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    std::mem::swap(&mut *ops.journal, journal);
    let mut out = Vec::new();
    let ps: Vec<String> = paths.iter().map(|p| p.to_str().unwrap().to_string()).collect();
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
        .map(|entry| entry.file_name().to_str().unwrap().to_string())
        .filter(|name| name.starts_with(bulkrename::TEMP_PREFIX))
        .collect();
    temps.sort();
    temps
}

type Stall = std::rc::Rc<std::cell::RefCell<Option<iomount::StuckGuard>>>;

fn mount_stalls_after(at: usize, dir: &Path) -> (Stall, preflight::HookGuard) {
    let mount = iomount::mount_key(dir, &iomount::mountinfo().unwrap());
    let stall = Stall::default();
    let held = stall.clone();
    let guard = preflight::on_after_rename(move |index| {
        if index == at {
            *held.borrow_mut() = Some(iomount::test_hold_stuck(mount.clone()));
        }
    });
    (stall, guard)
}

// On sshfs or a copy-fallback mount, a same-folder move creates a new inode.
// A stalled iomount must not make redo record the pre-rename inode for the staged file.
#[test]
fn a_same_folder_new_inode_swap_on_a_stalled_mount_still_undoes() {
    let dir = TestDir::new("redo-sshfs-swap");
    let (a, b) = (dir.file("a", "aaa"), dir.file("b", "bbb"));
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["b", "a"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    let a_ino = a.symlink_metadata().unwrap().ino();
    let fallback = arm_copy_fallback();
    let (stall, guard) = mount_stalls_after(0, dir.path());
    let err = redo(&mut journal).unwrap_err();
    drop((stall.borrow_mut().take(), guard, fallback));

    let temps = bulk_temps(dir.path());
    assert_eq!(temps.len(), 1, "{temps:?}");
    assert_ne!(dir.join(&temps[0]).symlink_metadata().unwrap().ino(), a_ino);
    assert!(err.msg.contains(&temps[0]), "hidden file unnamed: {}", err.msg);
    assert!(err.msg.contains("Undo restores them."), "{}", err.msg);

    assert_eq!(journal.undo().unwrap(), "bulkrename");
    assert!(bulk_temps(dir.path()).is_empty());
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
}

// Plain two-file batch: arm the new-inode fallback after step 0 and stall iomount after step 1.
// Redo must record the landed inode directly so undo restores both files instead of rejecting step 1.
#[test]
fn a_same_folder_new_inode_plain_batch_on_a_stalled_mount_still_undoes() {
    let dir = TestDir::new("redo-sshfs-plain");
    let (a, b) = (dir.file("a", "aaa"), dir.file("b", "bbb"));
    let (x, y) = (dir.join("x"), dir.join("y"));
    let mut journal = Journal::new();
    bulk(&mut journal, &[a.clone(), b.clone()], &["x", "y"]);
    assert_eq!(journal.undo().unwrap(), "bulkrename");

    let b_ino = b.symlink_metadata().unwrap().ino();
    let fallback = CopyFallbackGuard;
    let step_guard = preflight::on_after_step(move |index, _| {
        if index == 0 {
            renamecompat::test_force_fallback(true);
            renamecompat::test_force_copy_fallback(true);
        }
    });
    let (stall, rename_guard) = mount_stalls_after(1, dir.path());
    let outcome = redo(&mut journal);
    drop((stall.borrow_mut().take(), rename_guard, step_guard, fallback));

    assert_eq!(outcome.unwrap(), "bulkrename");
    assert_ne!(y.symlink_metadata().unwrap().ino(), b_ino);
    assert_eq!(journal.undo().unwrap(), "bulkrename");
    assert_eq!((read(&a), read(&b)), ("aaa".into(), "bbb".into()));
    assert!(!x.exists() && !y.exists());
}

type ParentProbe = Box<dyn FnMut()>;

thread_local! {
    static AFTER_PARENT_PROBE: std::cell::RefCell<Option<ParentProbe>> = const { std::cell::RefCell::new(None) };
}

struct ParentProbeGuard;

impl Drop for ParentProbeGuard {
    fn drop(&mut self) {
        AFTER_PARENT_PROBE.with(|slot| *slot.borrow_mut() = None);
    }
}

pub(super) fn after_parent_probe() {
    AFTER_PARENT_PROBE.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() {
            hook();
        }
    });
}

fn count_parent_probes(mut after: impl FnMut() + 'static) -> (Rc<Cell<usize>>, ParentProbeGuard) {
    let probes = Rc::new(Cell::new(0));
    let count = Rc::clone(&probes);
    AFTER_PARENT_PROBE.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(move || {
            count.set(count.get() + 1);
            after();
        }));
    });
    (probes, ParentProbeGuard)
}

fn cancelled_parent_probes(pre_cancel: bool) -> usize {
    use crate::backend::{mountinfo, newfolder};
    use std::sync::Arc;

    let dir = TestDir::new("redo-sshfs-cancel-parents");
    let dev = mountinfo::dev_majmin(dir.path().metadata().unwrap().dev());
    let _mount = iomount::test_hold_body(format!(
        "1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {dev} / {} rw - fuse.sshfs me@nas:/ rw\n",
        dir.path().display()
    ));
    let mut journal = Journal::new();
    let mut steps = Vec::new();
    let parents = ["a", "b", "c"].map(|name| dir.dir(name));
    for parent in &parents {
        steps.extend(newfolder::mkdir(parent, "new").unwrap().1);
    }
    journal.push(Entry { op: "mkdir".into(), steps });
    assert_eq!(journal.undo().unwrap(), "mkdir");

    let cancel = Arc::new(AtomicBool::new(pre_cancel));
    let set_cancel = Arc::clone(&cancel);
    let (probes, _hook) = count_parent_probes(move || set_cancel.store(true, Ordering::Relaxed));
    let error = journal.redo(1, &cancel, &channel().0).unwrap_err();
    assert_eq!(error.msg, "redo cancelled");
    for parent in parents {
        assert!(!parent.join("new").exists());
    }
    probes.get()
}

#[test]
fn sshfs_redo_pre_cancel_skips_all_parent_probes() {
    assert_eq!(cancelled_parent_probes(true), 0);
}

#[test]
fn sshfs_redo_cancel_after_one_parent_skips_the_rest() {
    assert_eq!(cancelled_parent_probes(false), 1);
}

// The path is inside sshfs, but its link leads to a folder on the local disk.
#[test]
fn redo_into_a_local_folder_never_probes_its_parent_early() {
    use crate::backend::{mountinfo, newfolder};

    let dir = TestDir::new("redo-sshfs-local-parent");
    let (remote, local) = (dir.dir("remote"), dir.dir("local"));
    let parent = dir.dir("local/in");
    std::os::unix::fs::symlink(&local, remote.join("link")).unwrap();
    let dev = parent.metadata().unwrap().dev();
    let _mount = iomount::test_hold_body(format!(
        "1 0 {} / / rw - ext4 /dev/a rw\n2 1 {} / {} rw - fuse.sshfs me@nas:/ rw\n",
        mountinfo::dev_majmin(dev),
        mountinfo::dev_majmin(dev ^ 1),
        remote.display()
    ));
    let mut journal = Journal::new();
    let (_, steps) = newfolder::mkdir(&remote.join("link/in"), "new").unwrap();
    journal.push(Entry { op: "mkdir".into(), steps });
    assert_eq!(journal.undo().unwrap(), "mkdir");
    let (probes, _hook) = count_parent_probes(|| {});
    assert_eq!(redo(&mut journal).unwrap(), "mkdir");
    assert_eq!(probes.get(), 0);
    assert!(parent.join("new").is_dir());
}
