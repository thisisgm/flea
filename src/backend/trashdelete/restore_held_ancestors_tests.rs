// Regression tests for held trashdelete multi-ancestor tracking in recovery batch tickets.
use super::*;
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::testdir::TestDir;
use recovery::batch::{FAIL, FSYNC_DIRS, SYNCFS_CALLS, TEST_FS_MAGIC};
use std::collections::BTreeSet;

const EXT4_MAGIC: i64 = 0xEF53;

struct BatchProbeGuard;
impl Drop for BatchProbeGuard {
    fn drop(&mut self) {
        TEST_FS_MAGIC.with(|slot| slot.set(None));
        FAIL.with(|fail| *fail.borrow_mut() = None);
    }
}

fn fixture_in(d: &TestDir, shown_targets: &[PathBuf]) -> Vec<Reviewed> {
    d.dir("files");
    d.dir("info");
    d.dir("recovery");
    shown_targets
        .iter()
        .enumerate()
        .map(|(index, original)| {
            d.file(
                &format!("info/item{index}.trashinfo"),
                &format!("[Trash Info]\nPath={}\n", original.display()),
            );
            let path = d.file(&format!("files/item{index}"), &format!("payload{index}"));
            let metadata = path.symlink_metadata().unwrap();
            Reviewed::inspect(path, &format!("l{}:{}", metadata.dev(), metadata.ino())).unwrap()
        })
        .collect()
}

fn synced_dirs_in(phase: &str) -> BTreeSet<PathBuf> {
    FSYNC_DIRS.with(|dirs| {
        dirs.borrow()
            .iter()
            .filter(|(p, _)| p == phase)
            .map(|(_, path)| path.clone())
            .collect()
    })
}

// Blocker 3: restoring into a multi-level missing chain (dest/a/b/c/file) under a held DestDir
// records the deepest existing ancestor (dest) and every created ancestor (a, a/b, a/b/c) in the batch ticket.
#[test]
fn held_trashdelete_restore_records_all_created_missing_ancestors_in_ticket() {
    let _g = BatchProbeGuard;
    let d = TestDir::new("trashdelete-held-ancestors");
    let dest = d.dir("dest").canonicalize().unwrap();
    let shown = vec![
        dest.join("a/b/c/item0"),
        dest.join("a/b/c/item1"),
    ];
    let reviewed = fixture_in(&d, &shown);
    let held = DestDir::recorded(&dest).unwrap();
    let held_targets = [
        held.at().join("a/b/c/item0"),
        held.at().join("a/b/c/item1"),
    ];

    TEST_FS_MAGIC.with(|slot| slot.set(Some(EXT4_MAGIC)));
    SYNCFS_CALLS.with(|count| count.set(0));
    FSYNC_DIRS.with(|dirs| dirs.borrow_mut().clear());

    let requests: Vec<_> = reviewed
        .iter()
        .zip(held_targets.iter())
        .map(|(item, target)| (item, target.as_path()))
        .collect();
    let results = restore_many(&requests, &d.join("recovery"));
    assert!(results.iter().all(Result::is_ok), "expected both held restores to succeed: {results:?}");
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);

    let moved_dirs = synced_dirs_in("completed moves");
    for expected in [
        dest.clone(),
        dest.join("a"),
        dest.join("a/b"),
        dest.join("a/b/c"),
    ] {
        let canon = std::fs::canonicalize(&expected).unwrap();
        assert!(
            moved_dirs.contains(&canon),
            "missing completed-moves fsync for ancestor {} (got: {moved_dirs:?})",
            canon.display()
        );
    }
    assert_eq!(std::fs::read_to_string(&shown[0]).unwrap(), "payload0");
    assert_eq!(std::fs::read_to_string(&shown[1]).unwrap(), "payload1");
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}

// Blocker 3b: on a restore failure after creating its own fresh multi-level missing ancestors under
// a held folder, every created ancestor (fail_root, a, a/b, a/b/c) is still tracked and synced in
// the ticket, while a succeeding item restores into a separate chain and the failed item stays in Trash.
#[test]
fn held_trashdelete_restore_tracks_created_ancestors_on_forced_failure() {
    let _g = BatchProbeGuard;
    let d = TestDir::new("trashdelete-held-ancestors-fail");
    let dest = d.dir("dest").canonicalize().unwrap();
    let ok_root = d.dir("dest/ok_root").canonicalize().unwrap();
    let fail_root = d.dir("dest/fail_root").canonicalize().unwrap();
    // Item 0 succeeds in its own chain; item 1 creates a separate fresh chain fail_root/a/b/c and
    // then fails in rename (ENAMETOOLONG on a 256-byte leaf), so item 1 alone creates and tracks
    // fail_root and fail_root/a/b/c before rolling back.
    let overlong_leaf = "z".repeat(256);
    let shown = vec![
        ok_root.join("sub/ok_item"),
        fail_root.join("a/b/c").join(&overlong_leaf),
    ];
    let reviewed = fixture_in(&d, &shown);
    let held = DestDir::recorded(&dest).unwrap();
    let held_targets = [
        held.at().join("ok_root/sub/ok_item"),
        held.at().join("fail_root/a/b/c").join(&overlong_leaf),
    ];

    TEST_FS_MAGIC.with(|slot| slot.set(Some(EXT4_MAGIC)));
    SYNCFS_CALLS.with(|count| count.set(0));
    FSYNC_DIRS.with(|dirs| dirs.borrow_mut().clear());

    let requests = [
        (&reviewed[0], held_targets[0].as_path()),
        (&reviewed[1], held_targets[1].as_path()),
    ];
    let results = restore_many(&requests, &d.join("recovery"));
    assert!(results[0].is_ok(), "first item restores: {:?}", results[0]);
    assert!(
        results[1].is_err(),
        "second item must fail in rename after creating its own missing ancestors"
    );
    assert_eq!(SYNCFS_CALLS.with(|count| count.get()), 0);
    assert!(
        fail_root.join("a/b/c").is_dir(),
        "failing item must have created its fresh missing ancestor chain before failing"
    );

    let moved_dirs = synced_dirs_in("completed moves");
    for expected in [
        ok_root.clone(),
        ok_root.join("sub"),
        fail_root.clone(),
        fail_root.join("a"),
        fail_root.join("a/b"),
        fail_root.join("a/b/c"),
    ] {
        let canon = std::fs::canonicalize(&expected).unwrap();
        assert!(
            moved_dirs.contains(&canon),
            "missing completed-moves fsync for ancestor {} on partial failure (got: {moved_dirs:?})",
            canon.display()
        );
    }
    assert_eq!(std::fs::read_to_string(&shown[0]).unwrap(), "payload0");
    assert_eq!(std::fs::read_to_string(&reviewed[1].path).unwrap(), "payload1");
    assert!(reviewed[1].info.exists(), "rolled-back Trash metadata must remain intact");
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
}
