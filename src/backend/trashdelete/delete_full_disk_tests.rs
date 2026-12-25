use super::*;
use crate::backend::testdir::TestDir;
use recovery::batch::{PROBE, SYNCFS_CALLS};

struct FaultReset;
impl Drop for FaultReset {
    fn drop(&mut self) {
        super::super::path::TEST_QUARANTINE_MKDIR_ERR.with(|s| *s.borrow_mut() = None);
        super::super::recovery::TEST_RECORD_WRITE_ERR.with(|s| *s.borrow_mut() = None);
    }
}

fn fixture(d: &TestDir, count: usize) -> (Manifest, Vec<PathBuf>, Vec<PathReview>) {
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
fn is_storage_full_matches_raw_os_errors_not_user_facing_text() {
    let drive_full = Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not create deletion quarantine",
        &std::io::Error::from_raw_os_error(libc::ENOSPC),
    );
    assert!(drive_full.to_string().contains("the drive is full"));
    assert!(is_storage_full(&drive_full), "ENOSPC quarantine mkdir must match");

    let quota_mkdir = Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not create deletion quarantine",
        &std::io::Error::from_raw_os_error(libc::EDQUOT),
    );
    assert!(quota_mkdir.to_string().contains("storage quota exceeded"));
    assert!(is_storage_full(&quota_mkdir), "EDQUOT quarantine mkdir must match");

    let kind_full = Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not create deletion quarantine",
        &std::io::Error::from(std::io::ErrorKind::StorageFull),
    );
    assert!(is_storage_full(&kind_full), "ErrorKind::StorageFull must match");

    let kind_quota = Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not create deletion quarantine",
        &std::io::Error::from(std::io::ErrorKind::QuotaExceeded),
    );
    assert!(is_storage_full(&kind_quota), "ErrorKind::QuotaExceeded must match");

    let record_enospc = Refusal::new(
        Outcome::NoRecord(Op::Delete),
        format!("Could not write the recovery record: {}", std::io::Error::from_raw_os_error(libc::ENOSPC)),
    )
    .because("the recovery record could not be written");
    assert!(record_enospc.to_string().contains("the recovery record could not be written"));
    assert!(is_storage_full(&record_enospc), "ENOSPC recovery record write must match");

    let record_edquot = Refusal::new(
        Outcome::NoRecord(Op::Delete),
        format!("Could not write the recovery record: {}", std::io::Error::from_raw_os_error(libc::EDQUOT)),
    )
    .because("the recovery record could not be written");
    assert!(is_storage_full(&record_edquot), "EDQUOT recovery record write must match");

    let non_english = Refusal::new(
        Outcome::NoRecord(Op::Delete),
        format!("Could not write the recovery record: Speicher voll (os error {})", libc::ENOSPC),
    )
    .because("the recovery record could not be written");
    assert!(is_storage_full(&non_english), "non-English strerror with os error 28 must match");

    let denied = Refusal::os(
        Outcome::Prepare(Op::Delete),
        "Could not create deletion quarantine",
        &std::io::Error::from_raw_os_error(libc::EACCES),
    );
    assert!(!is_storage_full(&denied), "EACCES must not match");
}

#[test]
fn full_disk_quarantine_mkdir_flushes_prepared_batch_and_retries() {
    let _reset = FaultReset;
    for code in [libc::ENOSPC, libc::EDQUOT] {
        let d = TestDir::new("del-fulldisk-mkdir");
        let (_m, paths, reviews) = fixture(&d, 8);
        let refs: Vec<_> = reviews.iter().collect();
        reset_counters();
        super::super::path::TEST_QUARANTINE_MKDIR_ERR.with(|s| *s.borrow_mut() = Some((3, code)));
        let (results, cancelled) = delete_batches(&refs, &d.join("recovery"), &Cancellation::default());
        assert!(!cancelled, "errno {code}: must not cancel");
        assert_eq!(results.len(), 8, "errno {code}: must return 8 results");
        assert!(results.iter().all(Result::is_ok), "errno {code}: flush-and-retry must succeed on all 8 items, got {results:?}");
        assert!(paths.iter().all(|p| !p.exists()), "errno {code}: all 8 files must be deleted");
        assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 6, "errno {code}: must split into 2 flushed batches (6 syncfs)");
        assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0, "errno {code}: no leftover records");
    }
}

#[test]
fn full_disk_record_write_flushes_prepared_batch_cleans_part_and_retries() {
    let _reset = FaultReset;
    for code in [libc::ENOSPC, libc::EDQUOT] {
        let d = TestDir::new("del-fulldisk-record");
        let (_m, paths, reviews) = fixture(&d, 8);
        let refs: Vec<_> = reviews.iter().collect();
        reset_counters();
        super::super::recovery::TEST_RECORD_WRITE_ERR.with(|s| *s.borrow_mut() = Some((3, code)));
        let (results, cancelled) = delete_batches(&refs, &d.join("recovery"), &Cancellation::default());
        assert!(!cancelled, "errno {code}: must not cancel");
        assert_eq!(results.len(), 8, "errno {code}: must return 8 results");
        assert!(results.iter().all(Result::is_ok), "errno {code}: flush-and-retry must succeed on all 8 items, got {results:?}");
        assert!(paths.iter().all(|p| !p.exists()), "errno {code}: all 8 files must be deleted");
        assert_eq!(SYNCFS_CALLS.with(|c| c.get()), 6, "errno {code}: must split into 2 flushed batches (6 syncfs)");
        assert_eq!(std::fs::read_dir(d.join("recovery")).unwrap().count(), 0, "errno {code}: no leftover .part or .review files");
    }
}
