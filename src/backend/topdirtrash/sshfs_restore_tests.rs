// Undo on sshfs: refusals that keep the destination, the mount boundary and a replaced Trash entry intact.
use super::*;
use crate::backend::testdir::TestDir;
use std::sync::mpsc;

fn seed_trashed(top: &Path, rel: &str, name: &str, body: &str) -> (locations::Location, PathBuf) {
    let loc = locations::at(top, true).into_iter().next().expect("trash created");
    std::fs::write(locations::fd_path(&loc.files).join(name), body).unwrap();
    let info = format!("[Trash Info]\nPath={rel}\nDeletionDate=2026-12-25T00:00:00\n");
    std::fs::write(locations::fd_path(&loc.info).join(info_name(OsStr::new(name))), info).unwrap();
    (loc, top.join(rel))
}

#[test]
fn restore_sshfs_refuses_destination_created_before_rename_and_on_eperm_fallback() {
    let d = TestDir::new("sshfs-restore-noreplace");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
    let (cancel, started) = (AtomicBool::new(false), AtomicBool::new(false));
    crate::backend::renamecompat::test_force_fallback(true);
    crate::backend::renamecompat::test_fail_hard_link(Some(crate::backend::renamecompat::EPERM));
    let raced = original.clone();
    crate::backend::renamecompat::test_before_fallback_link(Some(Box::new(move || {
        std::fs::write(&raced, "freshly saved").unwrap();
    })));
    let err = restore_sshfs_in(&loc, OsStr::new("doc.txt"), &original, &|| {}, &cancel, &started, || {})
        .expect_err("raced EPERM must refuse restore");
    assert_eq!(err, crate::backend::homerestore::RESTORE_TAKEN);
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "freshly saved");
    assert_eq!(std::fs::read_to_string(locations::fd_path(&loc.files).join("doc.txt")).unwrap(), "old payload");
}

#[test]
fn restore_sshfs_refuses_symlink_parent_escaping_mount() {
    let d = TestDir::new("sshfs-restore-symlink-escape");
    let mount = d.dir("mount").canonicalize().unwrap();
    let outside = d.dir("outside").canonicalize().unwrap();
    let (loc, original) = seed_trashed(&mount, "sub/deep/doc.txt", "doc.txt", "malicious");
    std::os::unix::fs::symlink(&outside, mount.join("sub")).unwrap();
    let (cancel, started) = (AtomicBool::new(false), AtomicBool::new(false));
    let err = restore_sshfs_in(&loc, OsStr::new("doc.txt"), &original, &|| {}, &cancel, &started, || {})
        .expect_err("symlink parent must be refused");
    assert_eq!(err, SYMLINK_REFUSED);
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing written outside mount");
    assert!(locations::fd_path(&loc.files).join("doc.txt").exists(), "payload stayed in Trash");
}

#[test]
fn restore_sshfs_times_out_on_silent_server_and_cancelled_worker_skips_rename() {
    let d = TestDir::new("sshfs-restore-silent");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "trashed");
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<Result<(), String>>();
    let rename_started = Arc::new(AtomicBool::new(false));
    let rs = Arc::clone(&rename_started);
    let orig = original.clone();
    let outcome = run_bounded_cancellable(Duration::from_millis(60), move |answered, cancelled| {
        let res = restore_sshfs_in(&loc, OsStr::new("doc.txt"), &orig, answered, cancelled, &rs, || {
            let _ = unblock_rx.recv_timeout(Duration::from_secs(2));
        });
        let _ = done_tx.send(res.clone());
        res
    });
    assert!(outcome.is_none(), "silent restore timed out promptly");
    assert!(!rename_started.load(Ordering::Acquire), "rename never started before timeout");
    let _ = unblock_tx.send(());
    let late = done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(late.unwrap_err(), RESTORE_TIMED_OUT);
    assert!(!original.exists(), "cancelled worker did not rename after timeout");
}

#[derive(Clone, Copy)]
enum Swap {
    Both,
    Payload,
    Record,
}

const OTHER_RECORD: &str = "[Trash Info]\nPath=doc.txt\nDeletionDate=2026-12-25T09:30:00\nX-Client=other\n";

// Another client removes the entry, or half of it, and trashes a different item from the same place under the same name.
fn replace_entry(files: &Path, info: &Path, swap: Swap) {
    let put = |path: PathBuf, body: &str| {
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, body).unwrap();
    };
    if !matches!(swap, Swap::Record) {
        put(files.join("doc.txt"), "another client's file");
    }
    if !matches!(swap, Swap::Payload) {
        put(info.join("doc.txt.trashinfo"), OTHER_RECORD);
    }
}

thread_local! {
    static RENAME_STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn undo_doc(loc: &locations::Location, original: &Path, before_rename: impl FnOnce()) -> Result<(), String> {
    let (cancel, started) = (AtomicBool::new(false), AtomicBool::new(false));
    let done = restore_sshfs_in(loc, OsStr::new("doc.txt"), original, &|| {}, &cancel, &started, before_rename);
    RENAME_STARTED.with(|flag| flag.set(started.load(Ordering::Acquire)));
    done
}

fn trash_dirs(loc: &locations::Location) -> (PathBuf, PathBuf) {
    (locations::fd_path(&loc.files), locations::fd_path(&loc.info))
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[test]
fn undo_refuses_a_trash_entry_replaced_between_the_read_and_the_rename() {
    for swap in [Swap::Both, Swap::Payload, Swap::Record] {
        let d = TestDir::new("sshfs-restore-replaced");
        let top = d.path().canonicalize().unwrap();
        let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
        let (files, info) = trash_dirs(&loc);
        let mut after = (String::new(), String::new());
        let err = undo_doc(&loc, &original, || {
            replace_entry(&files, &info, swap);
            after = (read(&files, "doc.txt"), read(&info, "doc.txt.trashinfo"));
        })
        .expect_err("a replaced entry is refused");
        assert_eq!(err, ENTRY_CHANGED);
        assert!(!RENAME_STARTED.with(|flag| flag.get()), "nothing left the Trash");
        assert!(original.symlink_metadata().is_err(), "nothing landed at the original location");
        assert_eq!((read(&files, "doc.txt"), read(&info, "doc.txt.trashinfo")), after);
    }
}

// The hook fires inside the rename, after the last check by name, where only the check on the landed item can see it.
fn undo_raced_inside_rename(loc: &locations::Location, original: &Path, swap: Swap) -> Result<(), String> {
    let (files, info) = trash_dirs(loc);
    crate::backend::renamecompat::test_force_fallback(true);
    crate::backend::renamecompat::test_before_fallback_link(Some(Box::new(move || {
        replace_entry(&files, &info, swap);
    })));
    undo_doc(loc, original, || {})
}

#[test]
fn undo_puts_back_an_entry_replaced_inside_the_rename() {
    let d = TestDir::new("sshfs-restore-replaced-late");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
    let (files, info) = trash_dirs(&loc);
    let err = undo_raced_inside_rename(&loc, &original, Swap::Both).expect_err("a late replacement is refused");
    assert_eq!(err, ENTRY_CHANGED);
    assert!(original.symlink_metadata().is_err(), "the replacement did not stay at the original location");
    assert_eq!(read(&files, "doc.txt"), "another client's file");
    assert_eq!(read(&info, "doc.txt.trashinfo"), OTHER_RECORD);
}

#[test]
fn undo_keeps_a_record_replaced_inside_the_rename() {
    let d = TestDir::new("sshfs-restore-record-late");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
    let (_, info) = trash_dirs(&loc);
    undo_raced_inside_rename(&loc, &original, Swap::Record).expect("the payload is still this step's, so it goes back");
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "old payload");
    assert_eq!(read(&info, "doc.txt.trashinfo"), OTHER_RECORD);
    assert_eq!(std::fs::read_dir(info).unwrap().count(), 1, "no claimed record left behind");
}

#[test]
fn undo_removes_its_own_record_and_leaves_no_claim() {
    let d = TestDir::new("sshfs-restore-own-record");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
    undo_doc(&loc, &original, || {}).expect("an unchanged entry goes back");
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "old payload");
    assert_eq!(std::fs::read_dir(locations::fd_path(&loc.info)).unwrap().count(), 0);
}
