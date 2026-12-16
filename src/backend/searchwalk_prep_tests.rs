use super::*;
use crate::backend::{searchindex::Index, searchread::read, testdir::TestDir};

fn batch_with_lookup() -> PrepBatch {
    let mut batch = PrepBatch::new(Index::new().walk_seeds());
    batch.lookup.resize(LOCAL_LOOKUP_LEN, EMPTY);
    batch
}

#[test]
fn search_prep_probes_collisions_and_resets_touched_slots() {
    let mut batch = batch_with_lookup();
    let hash = LOCAL_LOOKUP_MASK as u64;
    assert_eq!(batch.intern_local(b"first", hash, true).unwrap(), 0);
    assert_eq!(batch.intern_local(b"second", hash, true).unwrap(), 1);
    assert_eq!(batch.intern_local(b"first", hash, true).unwrap(), 0);
    assert_eq!(batch.intern_local(b"second", hash, true).unwrap(), 1);
    assert_eq!(batch.touched, [LOCAL_LOOKUP_MASK as u16, 0]);
    batch.clear();
    assert!(batch.touched.is_empty());
    assert!(batch.lookup.iter().all(|&id| id == EMPTY));
    assert_eq!(batch.intern_local(b"second", hash, true).unwrap(), 0);
    assert_eq!(batch.intern_local(b"second", hash, true).unwrap(), 0);
}

#[test]
fn search_prep_dedup_caps_inserts_without_losing_hits() {
    let mut batch = batch_with_lookup();
    for i in 0..LOCAL_DEDUP_CAP {
        assert_eq!(
            batch
                .intern_local(&i.to_le_bytes(), i as u64, true)
                .unwrap(),
            i as u32
        );
    }
    let at = LOCAL_DEDUP_CAP as u64;
    let first_extra = batch.intern_local(b"extra", at, true).unwrap();
    assert_ne!(batch.intern_local(b"extra", at, true).unwrap(), first_extra);
    assert_eq!(batch.touched.len(), LOCAL_DEDUP_CAP);
    assert_eq!(batch.lookup[at as usize], EMPTY);
    assert_eq!(
        batch.intern_local(&0usize.to_le_bytes(), 0, true).unwrap(),
        0
    );
}

#[test]
fn search_prep_skips_lookup_for_large_first_directory() {
    let fixture = TestDir::new("search-prep-first");
    for i in 0..LOCAL_DEDUP_CAP {
        fixture.file(&format!("name-{i}"), "");
    }
    let read = read(fixture.path()).expect("read large directory");
    let mut batch = PrepBatch::new(Index::new().walk_seeds());
    batch
        .push_directory(fixture.path(), PathBuf::new(), &read, false, None, None)
        .unwrap();
    assert_eq!(batch.row_count(), LOCAL_DEDUP_CAP);
    assert!(batch.lookup.is_empty());
    assert!(batch.touched.is_empty());
    batch
        .push_directory(fixture.path(), PathBuf::new(), &read, false, None, None)
        .unwrap();
    assert_eq!(batch.lookup.len(), LOCAL_LOOKUP_LEN);
    assert_eq!(batch.touched.len(), LOCAL_DEDUP_CAP);
}

#[test]
fn search_prep_releases_large_directory_buffers() {
    let mut batch = batch_with_lookup();
    batch.dirs.reserve(MAX_RETAINED_ITEMS + 1);
    batch.subdirs.reserve(MAX_RETAINED_ITEMS + 1);
    batch.clear();
    assert_eq!(batch.dirs.capacity(), 0);
    assert_eq!(batch.subdirs.capacity(), 0);
}
