use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::trashdelete::fuse_trash_tests::{fixture, replace_bytes};
use recovery::batch::Batch;

#[test]
fn r3_aliased_metadata_overwrite_is_preserved_at_deferred_batch_cleanup() {
    let d = TestDir::new("trash-fuse-aliased-batch");
    let _alias = claim_tests::Alias::on();
    let (item, original) = fixture(&d, "item", "file");
    let (replacement, bytes) = replace_bytes(&d, &item.info);
    let mut batch = Batch::default();
    let root = d.join("recovery");
    let prepared = item
        .prepare_claim(
            Op::Restore,
            &root,
            Some(&original),
            Some(batch.ticket(0)),
            file_claim::retains,
        )
        .unwrap();
    batch.include(&prepared.journal, &prepared.files).unwrap();
    batch.prepare().unwrap();
    let metadata = prepared.recovery.join("metadata");
    item.restore_prepared(&original, prepared, || {}).unwrap();
    let old_metadata = File::open(&metadata).unwrap();
    let expected = Identity::of(&old_metadata.metadata().unwrap());
    assert!(metadata.starts_with(d.path()) && d.join(".flea-test-sandbox").is_file());
    std::fs::rename(replacement, &metadata).unwrap();
    assert_eq!(identity(&metadata).unwrap(), expected);
    let mut invalidated = metadata.clone().into_os_string();
    invalidated.push(" (deleted)");
    assert_eq!(
        std::fs::read_link(format!("/proc/self/fd/{}", old_metadata.as_raw_fd())).unwrap(),
        PathBuf::from(invalidated)
    );
    let failures = batch.finish();
    assert_eq!(
        failures.len(),
        1,
        "batch cleanup accepted the overwritten metadata"
    );
    assert_eq!(
        (failures[0].0, failures[0].1.outcome()),
        (0, &Outcome::RecordLeft(Some(Op::Restore)))
    );
    assert_eq!(std::fs::read(metadata).unwrap(), bytes);
    assert_eq!(std::fs::read_to_string(original).unwrap(), "payload");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
}
