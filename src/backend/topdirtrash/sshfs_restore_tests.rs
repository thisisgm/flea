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
    let signals = RestoreSignals { answered: &|| {}, cancelled: &cancel, rename_started: &started };
    let err = restore_in(TargetTrash::Ready(&loc), OsStr::new("doc.txt"), &original, &signals, || {})
        .expect_err("raced EPERM must refuse restore");
    assert_eq!(err, crate::backend::homerestore::RESTORE_TAKEN.into());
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
    let signals = RestoreSignals { answered: &|| {}, cancelled: &cancel, rename_started: &started };
    let err = restore_in(TargetTrash::Ready(&loc), OsStr::new("doc.txt"), &original, &signals, || {})
        .expect_err("symlink parent must be refused");
    assert_eq!(err, SYMLINK_REFUSED.into());
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing written outside mount");
    assert!(locations::fd_path(&loc.files).join("doc.txt").exists(), "payload stayed in Trash");
}

#[test]
fn restore_sshfs_times_out_on_silent_server_and_cancelled_worker_skips_rename() {
    let d = TestDir::new("sshfs-restore-silent");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "trashed");
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<Result<(), RestoreError>>();
    let rename_started = Arc::new(AtomicBool::new(false));
    let rs = Arc::clone(&rename_started);
    let orig = original.clone();
    let outcome = run_bounded_cancellable(Duration::from_millis(60), move |answered, cancelled| {
        let signals = RestoreSignals { answered, cancelled, rename_started: &rs };
        let res = restore_in(TargetTrash::Ready(&loc), OsStr::new("doc.txt"), &orig, &signals, || {
            let _ = unblock_rx.recv_timeout(Duration::from_secs(2));
        });
        let _ = done_tx.send(res.clone());
        res
    });
    assert!(outcome.is_none(), "silent restore timed out promptly");
    assert!(!rename_started.load(Ordering::Acquire), "rename never started before timeout");
    let _ = unblock_tx.send(());
    let late = done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(late.unwrap_err(), RESTORE_TIMED_OUT.into());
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
    let signals = RestoreSignals { answered: &|| {}, cancelled: &cancel, rename_started: &started };
    let done = restore_in(TargetTrash::Ready(loc), OsStr::new("doc.txt"), original, &signals, before_rename)
        .map_err(RestoreError::alone);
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

// No hook is armed, so the payload goes through the direct hard link; the entry changes after the last check by name.
fn undo_raced_before_the_direct_link(loc: &locations::Location, original: &Path, swap: Swap) -> Result<(), String> {
    use std::sync::atomic::AtomicUsize;
    let (files, info) = trash_dirs(loc);
    let (armed, checked) = (AtomicBool::new(false), AtomicUsize::new(0));
    let answered = || {
        // The two checks by name are the first two answers after before_rename.
        if armed.load(Ordering::Acquire) && checked.fetch_add(1, Ordering::AcqRel) == 1 {
            replace_entry(&files, &info, swap);
        }
    };
    let (cancel, started) = (AtomicBool::new(false), AtomicBool::new(false));
    let signals = RestoreSignals { answered: &answered, cancelled: &cancel, rename_started: &started };
    assert!(!fallback_hooks_armed(), "the direct link is the path under test");
    let done = restore_in(TargetTrash::Ready(loc), OsStr::new("doc.txt"), original, &signals, || {
        armed.store(true, Ordering::Release);
    })
    .map_err(RestoreError::alone);
    assert!(started.load(Ordering::Acquire), "the checks by name passed");
    done
}

#[test]
fn undo_puts_back_an_entry_replaced_before_the_direct_link() {
    for swap in [Swap::Both, Swap::Payload] {
        let d = TestDir::new("sshfs-restore-direct-late");
        let top = d.path().canonicalize().unwrap();
        let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
        let (files, info) = trash_dirs(&loc);
        let own_record = read(&info, "doc.txt.trashinfo");
        let err = undo_raced_before_the_direct_link(&loc, &original, swap).expect_err("a late replacement is refused");
        assert_eq!(err, ENTRY_CHANGED);
        assert!(original.symlink_metadata().is_err(), "the replacement did not stay at the original location");
        assert_eq!(read(&files, "doc.txt"), "another client's file");
        let record = if matches!(swap, Swap::Both) { OTHER_RECORD } else { &own_record };
        assert_eq!(read(&info, "doc.txt.trashinfo"), record, "the record is back under its name");
        assert_eq!(std::fs::read_dir(&info).unwrap().count(), 1, "no claimed record left behind");
    }
}

#[test]
fn undo_keeps_a_record_replaced_before_the_direct_link() {
    let d = TestDir::new("sshfs-restore-direct-record");
    let top = d.path().canonicalize().unwrap();
    let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
    let (files, info) = trash_dirs(&loc);
    undo_raced_before_the_direct_link(&loc, &original, Swap::Record).expect("the payload is still this step's");
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "old payload");
    assert!(files.join("doc.txt").symlink_metadata().is_err());
    assert_eq!(read(&info, "doc.txt.trashinfo"), OTHER_RECORD);
    assert_eq!(std::fs::read_dir(info).unwrap().count(), 1, "no claimed record left behind");
}

#[test]
fn a_connection_lost_at_the_rename_leaves_the_outcome_unknown_and_other_errors_do_not() {
    const EACCES: i32 = 13;
    const ENOTCONN: i32 = 107;
    for (code, unknown) in [(ENOTCONN, true), (EACCES, false)] {
        let d = TestDir::new("sshfs-restore-lost");
        let top = d.path().canonicalize().unwrap();
        let (loc, original) = seed_trashed(&top, "doc.txt", "doc.txt", "old payload");
        crate::backend::renamecompat::test_fail_renameat2(code);
        let (cancel, started) = (AtomicBool::new(false), AtomicBool::new(false));
        let signals = RestoreSignals { answered: &|| {}, cancelled: &cancel, rename_started: &started };
        let err = restore_in(TargetTrash::Ready(&loc), OsStr::new("doc.txt"), &original, &signals, || {}).unwrap_err();
        assert_eq!(err.unknown, unknown, "{code}");
        assert!(!err.msg.contains("unknown"), "the reason alone: {}", err.msg);
        let said = err.alone().matches("; whether the item was restored is unknown").count();
        assert_eq!(said, usize::from(unknown), "{code}");
    }
}

#[test]
fn a_landed_item_that_cannot_be_read_is_unknown() {
    let d = TestDir::new("sshfs-restore-unread");
    let kept = identity_of(&d.file("kept.txt", "kept")).unwrap();
    let err = verify_landed(&d.join("gone.txt"), &d.join("back.txt"), &kept).unwrap_err();
    assert_eq!(err, RestoreError::unknown(RESTORE_TIMED_OUT));
    assert_eq!(err.alone(), "The Trash took too long to answer; whether the item was restored is unknown");
}

#[test]
fn a_connection_lost_while_a_wrong_item_goes_back_is_unknown() {
    const ENOTCONN: i32 = 107;
    let d = TestDir::new("sshfs-restore-put-back");
    let landed = d.file("landed.txt", "another client's file");
    crate::backend::renamecompat::test_fail_renameat2(ENOTCONN);
    assert!(put_back(&landed, &d.join("back.txt")).unknown);
    let taken = d.file("taken.txt", "in the way");
    assert_eq!(put_back(&landed, &taken), ENTRY_STRANDED.into());
    assert_eq!(put_back(&landed, &d.join("back.txt")), ENTRY_CHANGED.into());
}
