use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::trashdelete::recovery::{recover, RecordInput, Recovery};
use crate::backend::trashdelete::{identity, open_dir, PathReview, NEXT};
use crate::backend::trashmanifest::{Cancellation, Manifest, Outcome};
use std::cell::Cell;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::Ordering;

#[path = "gvfs_claim_fix_tests.rs"]
mod fix_tests;
#[path = "gvfs_claim_recovery_tests.rs"]
mod recovery_tests;

thread_local! {
    static SIMULATED_GVFS: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn simulated_gvfs() -> bool {
    SIMULATED_GVFS.with(Cell::get)
}

struct EnvGuard;
impl EnvGuard {
    fn start(gvfs: bool, deny_quarantine: bool) -> Self {
        SIMULATED_GVFS.with(|v| v.set(gvfs));
        crate::backend::trashdelete::rename::set_deny_quarantine_move(deny_quarantine);
        Self
    }
}
impl Drop for EnvGuard {
    fn drop(&mut self) {
        SIMULATED_GVFS.with(|v| v.set(false));
        crate::backend::trashdelete::rename::set_deny_quarantine_move(false);
        crate::backend::trashdelete::rename::set_fail_same_dir_after_rename(false);
        crate::backend::trashdelete::rename::set_fail_putback(false);
    }
}

fn assert_clean(dir: &Path, recovery: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        for entry in std::fs::read_dir(&cur).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            assert!(
                !name.as_bytes().starts_with(b".flea-delete-"),
                "leftover {:?}",
                entry.path()
            );
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            }
        }
    }
    if recovery.exists() {
        for entry in std::fs::read_dir(recovery).unwrap() {
            assert!(!entry
                .unwrap()
                .file_name()
                .as_bytes()
                .ends_with(b".review"));
        }
    }
}

fn prepare_review(path: &Path, scratch: &Path) -> PathReview {
    let mut manifest = Manifest::new(scratch).unwrap();
    let (review, _) = PathReview::prepare(
        path.to_path_buf(),
        &mut manifest,
        scratch,
        &Cancellation::default(),
    )
    .unwrap();
    review
}

fn make_crash_journal(
    source: &Path,
    recovery_root: &Path,
    scratch: &Path,
) -> (PathReview, String, PathBuf, PathBuf, Recovery) {
    let review = prepare_review(source, scratch);
    let parent_path = source.parent().unwrap();
    let parent = open_dir(parent_path).unwrap();
    let qname = format!(
        ".flea-delete-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let qpath = parent_path.join(&qname);
    std::fs::create_dir(&qpath).unwrap();
    let qdir = open_dir(&qpath).unwrap();
    let payload = identity(source).unwrap();
    let journal = Recovery::begin(
        recovery_root,
        RecordInput {
            source,
            parent: &parent,
            payload: &payload,
            paired: None,
            quarantine_path: &qpath,
            quarantine: &qdir,
            tree: Some(review.tree()),
            destination: None,
            in_place: payload.directory(),
        },
    )
    .unwrap();
    let rec = recovery_root.join(format!("{qname}.review"));
    (review, qname, qpath, rec, journal)
}

fn make_crash_record(
    source: &Path,
    recovery_root: &Path,
    scratch: &Path,
) -> (PathReview, String, PathBuf, PathBuf) {
    make_crash_record_at(source, recovery_root, scratch, None)
}

fn make_crash_record_at(
    source: &Path,
    recovery_root: &Path,
    scratch: &Path,
    at: Option<u64>,
) -> (PathReview, String, PathBuf, PathBuf) {
    let (review, qname, qpath, rec, mut journal) =
        make_crash_journal(source, recovery_root, scratch);
    if let Some(offset) = at {
        journal.record_same_dir_claim(offset).unwrap();
    }
    drop(journal);
    (review, qname, qpath, rec)
}

fn find_node_offset(review: &PathReview, rel: &Path) -> u64 {
    let tree = review.tree();
    let mut cursor = tree.start();
    loop {
        let at = cursor - tree.start();
        let bytes = tree.next(&mut cursor).unwrap().unwrap();
        if Node::decode(&bytes).unwrap().relative == rel {
            return at;
        }
    }
}

fn assert_recover_ok(root: &Path, recovery: &Path) {
    let rep = recover(recovery).unwrap();
    assert_eq!(
        (rep.recovered, rep.failures.len()),
        (1, 0),
        "{:?}",
        rep.failures
    );
    assert_clean(root, recovery);
}

fn assert_recover_fail(recovery: &Path) {
    let rep = recover(recovery).unwrap();
    assert_eq!((rep.recovered, rep.failures.len()), (0, 1));
}

#[test]
fn gvfs_same_dir_fallback_deletes_files_colliding_names_and_trees() {
    let d = TestDir::new("gvfs-claim-fallback");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();

    // Guest SMB shape: quarantine move denied -> falls back to same-dir hidden claim.
    {
        let _g = EnvGuard::start(true, true);
        for name in ["one.txt", "f0.txt", "f1.txt", "f2.txt", "f3.txt", "f4.txt"] {
            let p = d.join(name);
            std::fs::write(&p, name.as_bytes()).unwrap();
            prepare_review(&p, &scratch).delete(&recovery).unwrap();
            assert!(!p.exists());
        }
        for folder in ["a", "b"] {
            std::fs::create_dir_all(d.join(folder)).unwrap();
            let p = d.join(folder).join("same.txt");
            std::fs::write(&p, folder.as_bytes()).unwrap();
            prepare_review(&p, &scratch).delete(&recovery).unwrap();
            assert!(!p.exists());
        }
        let tree = d.join("tree");
        std::fs::create_dir_all(tree.join("sub/deep")).unwrap();
        for (rel, body) in [("a.txt", "a"), ("sub/b.txt", "b"), ("sub/deep/c.txt", "c")] {
            std::fs::write(tree.join(rel), body).unwrap();
        }
        prepare_review(&tree, &scratch).delete(&recovery).unwrap();
        assert!(!tree.exists());
        assert_clean(d.path(), &recovery);
    }

    // Authenticated share: quarantine move allowed -> normal path succeeds.
    {
        let _g = EnvGuard::start(true, false);
        let auth = d.join("auth.txt");
        std::fs::write(&auth, b"auth").unwrap();
        prepare_review(&auth, &scratch).delete(&recovery).unwrap();
        assert!(!auth.exists());
        assert_clean(d.path(), &recovery);
    }

    // Non-GVFS path never takes the same-dir fallback when quarantine move is denied.
    {
        let _g = EnvGuard::start(false, true);
        let local = d.join("local.txt");
        std::fs::write(&local, b"keep-local").unwrap();
        let err = prepare_review(&local, &scratch)
            .delete(&recovery)
            .unwrap_err();
        assert!(matches!(err.outcome(), Outcome::Prepare(_)));
        assert_eq!(std::fs::read(&local).unwrap(), b"keep-local");
        assert_clean(d.path(), &recovery);
    }
}

#[test]
fn gvfs_same_dir_fallback_keeps_all_refusals() {
    let d = TestDir::new("gvfs-claim-refusals");
    let (scratch, recovery) = (d.join("scratch"), d.join("recovery"));
    std::fs::create_dir_all(&scratch).unwrap();
    let _g = EnvGuard::start(true, true);

    let changed = d.join("changed.txt");
    std::fs::write(&changed, b"before").unwrap();
    let r1 = prepare_review(&changed, &scratch);
    std::fs::write(&changed, b"after-longer").unwrap();
    assert!(matches!(
        r1.delete(&recovery).unwrap_err().outcome(),
        Outcome::ItemChanged
    ));
    assert_eq!(std::fs::read(&changed).unwrap(), b"after-longer");

    let swapped = d.join("swapped.txt");
    std::fs::write(&swapped, b"12345").unwrap();
    let r2 = prepare_review(&swapped, &scratch);
    let tmp = d.join("new.tmp");
    std::fs::write(&tmp, b"abcde").unwrap();
    std::fs::rename(&tmp, &swapped).unwrap();
    assert!(matches!(
        r2.delete(&recovery).unwrap_err().outcome(),
        Outcome::ItemChanged
    ));
    assert_eq!(std::fs::read(&swapped).unwrap(), b"abcde");

    let gone = d.join("gone.txt");
    std::fs::write(&gone, b"hello").unwrap();
    let r3 = prepare_review(&gone, &scratch);
    std::fs::rename(&gone, d.join("moved.txt")).unwrap();
    assert!(matches!(
        r3.delete(&recovery).unwrap_err().outcome(),
        Outcome::Changed
    ));
    assert_eq!(std::fs::read(d.join("moved.txt")).unwrap(), b"hello");

    let folder = d.join("dir");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("orig.txt"), b"orig").unwrap();
    let r4 = prepare_review(&folder, &scratch);
    std::fs::write(folder.join("arrived.txt"), b"new").unwrap();
    assert!(matches!(
        r4.delete(&recovery).unwrap_err().outcome(),
        Outcome::ItemChanged
    ));
    assert_eq!(std::fs::read(folder.join("arrived.txt")).unwrap(), b"new");
    assert_clean(d.path(), &recovery);
}
