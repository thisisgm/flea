use super::*;
use crate::backend::testdir::TestDir;
use recovery::batch::{Batch, FAIL, NO_SYNCFS, PROBE, SYNCFS_CALLS};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Guard(&'static str);
impl Guard {
    fn fail(phase: &'static str) -> Self {
        FAIL.with(|f| *f.borrow_mut() = Some(phase.to_string()));
        Self("fail")
    }
    fn no_syncfs() -> Self {
        NO_SYNCFS.with(|f| f.set(true));
        Self("no_syncfs")
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        if self.0 == "fail" {
            FAIL.with(|f| *f.borrow_mut() = None);
        } else {
            NO_SYNCFS.with(|f| f.set(false));
        }
    }
}

fn path_fixture(d: &TestDir, count: usize) -> (Manifest, Vec<PathBuf>, Vec<PathReview>) {
    d.dir("src");
    d.dir("recovery");
    let mut manifest = Manifest::new(d.path()).unwrap();
    let mut paths = Vec::with_capacity(count);
    let mut reviews = Vec::with_capacity(count);
    for i in 0..count {
        let p = d.file(&format!("src/file_{i:03}.txt"), &format!("data{i}"));
        let (r, _) =
            PathReview::prepare(p.clone(), &mut manifest, d.path(), &Cancellation::default())
                .unwrap();
        paths.push(p);
        reviews.push(r);
    }
    (manifest, paths, reviews)
}

fn reset_counters() {
    PROBE.with(|p| p.borrow_mut().clear());
    SYNCFS_CALLS.with(|c| c.set(0));
    recovery::ITEM_BARRIERS.with(|c| c.set(0));
    let _ = FolderSyncs::take_synced();
}

#[test]
fn delete_batches_128_paths_with_bounded_syncs() {
    let d1 = TestDir::new("del-batch-128-paths");
    let (_m1, paths, reviews) = path_fixture(&d1, 128);
    let refs: Vec<_> = reviews.iter().collect();
    reset_counters();
    let (results, cancelled) =
        delete_paths_many(&refs, &d1.join("recovery"), &Cancellation::default());
    assert!(!cancelled && results.len() == 128 && results.iter().all(Result::is_ok));
    assert_eq!(recovery::ITEM_BARRIERS.with(|c| c.get()), 0);
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 6, "2 chunks x 3 phases");
    assert_eq!(
        PROBE.with(|p| p.borrow().clone()),
        [
            "preparation",
            "empty quarantines",
            "completion markers",
            "preparation",
            "empty quarantines",
            "completion markers",
        ]
    );
    assert!(FolderSyncs::take_synced().len() <= 2);
    assert!(paths.iter().all(|p| !p.exists()));
    assert_eq!(std::fs::read_dir(d1.join("recovery")).unwrap().count(), 0);
}

#[test]
fn small_selections_and_fuse_mounts_keep_per_file_fsync_without_syncfs() {
    let d1 = TestDir::new("del-batch-small");
    let few = RESTORE_BATCH_ITEMS - 1;
    let (_m1, paths, reviews) = path_fixture(&d1, few);
    reset_counters();
    let refs: Vec<_> = reviews.iter().collect();
    let (res, cancelled) =
        delete_paths_many(&refs, &d1.join("recovery"), &Cancellation::default());
    assert!(!cancelled && res.len() == few && res.iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 0);
    assert_eq!(recovery::ITEM_BARRIERS.with(|c| c.get()), 2 * few);
    assert!(paths.iter().all(|p| !p.exists()));

    let d2 = TestDir::new("del-batch-fuse-fallback");
    let (_m2, paths2, reviews2) = path_fixture(&d2, 4);
    let _no_syncfs = Guard::no_syncfs();
    reset_counters();
    let refs: Vec<_> = reviews2.iter().collect();
    let (res, cancelled) = delete_batches(&refs, &d2.join("recovery"), &Cancellation::default());
    assert!(!cancelled && res.len() == 4 && res.iter().all(Result::is_ok));
    assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 0);
    assert_eq!(recovery::ITEM_BARRIERS.with(|c| c.get()), 8);
    assert!(paths2.iter().all(|p| !p.exists()));
}

#[test]
fn delete_batch_crash_between_every_two_phases_recovers_cleanly() {
    // PathReview crash stages: 0 before claim, 1 claimed in quarantine, 2 payload removed before FINISHED.
    for stage in 0..3 {
        let d = TestDir::new("del-path-crash");
        let (_m, paths, reviews) = path_fixture(&d, 3);
        let mut batch = Batch::for_op(Op::Delete);
        let prepared: Vec<_> = reviews
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let p = r
                    .prepare_delete(&d.join("recovery"), Some(batch.ticket(i)))
                    .unwrap();
                batch.include(&p.journal, &p.parent).unwrap();
                p
            })
            .collect();
        batch.prepare().unwrap();
        if stage >= 1 {
            let claimed = prepared[0].recovery.join("payload");
            d.assert_contains(&paths[0]);
            d.assert_contains(&claimed);
            std::fs::rename(&paths[0], &claimed).unwrap();
        }
        if stage == 2 {
            let claimed = prepared[0].recovery.join("payload");
            d.assert_contains(&claimed);
            std::fs::remove_file(&claimed).unwrap();
        }
        assert_eq!(
            recover(&d.join("recovery")).unwrap().recovered,
            0,
            "active records stay locked"
        );
        drop(prepared);
        drop(batch);
        let report = recover(&d.join("recovery")).unwrap();
        assert_eq!(report.recovered, 3);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
        assert_eq!(paths[0].exists(), stage < 2);
        assert!(paths[1].exists() && paths[2].exists());
    }
}

#[test]
fn delete_batch_barrier_failures_preserve_recovery_and_replay_cleanly() {
    for phase in ["preparation", "empty quarantines", "completion markers"] {
        let d = TestDir::new("del-path-barrier-fail");
        let (_m, paths, reviews) = path_fixture(&d, 3);
        let refs: Vec<_> = reviews.iter().collect();
        let fault = Guard::fail(phase);
        let (results, _) = delete_batches(&refs, &d.join("recovery"), &Cancellation::default());
        drop(fault);
        for res in &results {
            let expected = if phase == "preparation" {
                Outcome::NoRecord(Op::Delete)
            } else {
                Outcome::RecordLeft(Some(Op::Delete))
            };
            assert_eq!(res.as_ref().unwrap_err().outcome(), &expected);
        }
        if phase == "preparation" {
            assert!(paths.iter().all(|p| p.exists()));
            assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);
        } else {
            assert!(paths.iter().all(|p| !p.exists()));
            assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 3);
            let report = recover(&d.join("recovery")).unwrap();
            assert_eq!(report.recovered, 3);
            assert!(report.failures.is_empty());
        }
    }
}

#[test]
fn delete_batch_rechecks_changed_replaced_and_removed_files_and_readonly_dirs() {
    let d = TestDir::new("del-batch-mutated");
    let (_m, paths, reviews) = path_fixture(&d, 4);
    let mut batch = Batch::for_op(Op::Delete);
    let mut prepared: Vec<_> = reviews
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let p = r
                .prepare_delete(&d.join("recovery"), Some(batch.ticket(i)))
                .unwrap();
            batch.include(&p.journal, &p.parent).unwrap();
            p
        })
        .collect();
    batch.prepare().unwrap();
    std::fs::write(&paths[0], "modified-content").unwrap();
    d.replace_file(&paths[1], "replacement");
    d.assert_contains(&paths[2]);
    std::fs::remove_file(&paths[2]).unwrap();
    let r0 = reviews[0].delete_prepared(prepared.remove(0), || {});
    let r1 = reviews[1].delete_prepared(prepared.remove(0), || {});
    let r2 = reviews[2].delete_prepared(prepared.remove(0), || {});
    let r3 = reviews[3].delete_prepared(prepared.remove(0), || {});
    assert!(r0.is_err() && r1.is_err() && r2.is_err() && r3.is_ok());
    assert!(batch.finish().is_empty());
    assert_eq!(std::fs::read_to_string(&paths[0]).unwrap(), "modified-content");
    assert_eq!(std::fs::read_to_string(&paths[1]).unwrap(), "replacement");
    assert!(!paths[2].exists() && !paths[3].exists());
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);

    let d2 = TestDir::new("del-batch-perms");
    let ro_parent = d2.dir("ro_parent");
    let keep_a = d2.file("ro_parent/a", "keep");
    let keep_b = d2.file("ro_parent/b", "keep");
    let ok_tree = d2.dir("ok_tree");
    let ro_sub = d2.dir("ok_tree/ro_sub");
    d2.file("ok_tree/ro_sub/inner", "gone");
    let raw_name = OsString::from_vec(b"raw-\xff-\xfe.bin".to_vec());
    let raw_path = d2.path().join(&raw_name);
    std::fs::write(&raw_path, b"bytes").unwrap();
    std::fs::set_permissions(&ro_sub, std::fs::Permissions::from_mode(0o500)).unwrap();
    let mut manifest = Manifest::new(d2.path()).unwrap();
    let (ra, _) =
        PathReview::prepare(keep_a.clone(), &mut manifest, d2.path(), &Cancellation::default())
            .unwrap();
    let (rb, _) =
        PathReview::prepare(keep_b.clone(), &mut manifest, d2.path(), &Cancellation::default())
            .unwrap();
    let (rt, _) =
        PathReview::prepare(ok_tree.clone(), &mut manifest, d2.path(), &Cancellation::default())
            .unwrap();
    let (rr, _) =
        PathReview::prepare(raw_path.clone(), &mut manifest, d2.path(), &Cancellation::default())
            .unwrap();
    std::fs::set_permissions(&ro_parent, std::fs::Permissions::from_mode(0o500)).unwrap();
    let (res, cancelled) = delete_batches(
        &[&ra, &rb, &rt, &rr],
        &d2.join("recovery"),
        &Cancellation::default(),
    );
    std::fs::set_permissions(&ro_parent, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!cancelled && res.len() == 4);
    assert!(res[0].is_err() && res[1].is_err() && res[2].is_ok() && res[3].is_ok());
    assert!(keep_a.exists() && keep_b.exists() && !ok_tree.exists() && !raw_path.exists());
    assert_eq!(std::fs::read_dir(d2.join("recovery")).unwrap().count(), 0);
}

#[test]
fn delete_batch_handles_cancel_and_large_folders() {
    let d = TestDir::new("del-batch-cancel");
    let (_m, paths, reviews) = path_fixture(&d, 4);
    let cancel = Cancellation::operation(Arc::new(AtomicBool::new(true)));
    let refs: Vec<_> = reviews.iter().collect();
    let (res, cancelled) = delete_batches(&refs, &d.join("recovery"), &cancel);
    assert!(cancelled && res.is_empty());
    assert!(paths.iter().all(|p| p.exists()));
    assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0);

    let d2 = TestDir::new("del-batch-many-nested");
    let mut manifest = Manifest::new(d2.path()).unwrap();
    let mut roots = Vec::new();
    let mut reviews = Vec::new();
    for dir_i in 0..4 {
        let dir = d2.dir(&format!("tree_{dir_i}"));
        for f_i in 0..40 {
            d2.file(&format!("tree_{dir_i}/sub_{f_i:02}.txt"), "x");
        }
        let (r, _) =
            PathReview::prepare(dir.clone(), &mut manifest, d2.path(), &Cancellation::default())
                .unwrap();
        roots.push(dir);
        reviews.push(r);
    }
    let refs: Vec<_> = reviews.iter().collect();
    let (res, cancelled) = delete_batches(&refs, &d2.join("recovery"), &Cancellation::default());
    assert!(!cancelled && res.len() == 4 && res.iter().all(Result::is_ok));
    assert!(roots.iter().all(|p| !p.exists()));
    assert_eq!(std::fs::read_dir(d2.join("recovery")).unwrap().count(), 0);
}
