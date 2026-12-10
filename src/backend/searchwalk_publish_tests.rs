use super::*;
use crate::backend::{searchnames::SLAB, searchread::read, testdir::TestDir};
use std::path::PathBuf;

fn test_reader<'a>(
    index: &'a Mutex<Index>,
    root: &'a Path,
    reader: &'a Reader<'a>,
    probes: &'a WalkProbes,
) -> BatchReader<'a, 'a> {
    BatchReader {
        index,
        root,
        hidden: false,
        reader,
        probes,
        watch: None,
    }
}

fn stage(batch: &mut PrepBatch, path: &Path, rel: impl Into<PathBuf>, hint: Option<DirHint>) {
    let read = read(path).expect("read prepared directory");
    batch
        .push_directory(path, rel.into(), &read, false, None, hint)
        .expect("stage prepared directory");
}

#[test]
fn search_prepared_fast_and_slow_rows_match() {
    let fixture = TestDir::new("search-prepared-parity");
    fixture.dir("first/child");
    fixture.dir("second");
    fixture.file("first/shared", "");
    fixture.file("second/shared", "");
    fixture.file("second/caf\u{e9}", "");
    let run = |slow| {
        let mut force_slow = slow;
        let mut index = Index::new();
        let mut batch = PrepBatch::new(index.walk_seeds());
        stage(&mut batch, &fixture.join("first"), "first", None);
        stage(&mut batch, &fixture.join("second"), "second", None);
        let (view, dirs, _, resolved) = batch.publish_parts();
        for dir in dirs {
            assert!(
                index
                    .push_prepared_dir(&view, dir, resolved, &mut force_slow)
                    .0
            );
        }
        assert_eq!(force_slow, slow);
        assert_eq!(index.prepared_fast_dirs, if slow { 0 } else { 2 });
        assert_eq!(index.partial, None);
        assert_eq!(index.len(), 4);
        (0..index.len())
            .map(|row| index.result(row))
            .collect::<Vec<_>>()
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn search_prepared_publish_drops_failed_children_and_resolves_shared_names() {
    let fixture = TestDir::new("search-prepared-refusal");
    fixture.dir("first/accepted");
    fixture.dir("failed/dropped");
    fixture.dir("later");
    fixture.file("later/dropped", "");
    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
    let reader = Reader::new("");
    let reader = test_reader(&index, fixture.path(), &reader, &probes);
    let seeds = index.lock().expect("lock index").walk_seeds();
    let mut batch = PrepBatch::new(seeds);
    stage(&mut batch, &fixture.join("first"), "first", None);
    // The synthetic parent exceeds the name slab, leaving its child's local name unresolved.
    stage(
        &mut batch,
        &fixture.join("failed"),
        "x".repeat(SLAB + 1),
        None,
    );
    stage(&mut batch, &fixture.join("later"), "later", None);
    let mut children = Vec::new();
    assert_eq!(publish(&reader, &mut batch, &mut children), 2);
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].dir, fixture.join("first/accepted"));
    let index = index.lock().expect("lock index");
    assert_eq!(index.partial, Some("capacity"));
    assert_eq!(index.len(), 2);
    assert_eq!(index.path(1), "later/dropped");
}

#[test]
fn search_prepared_publish_resolves_names_skipped_for_path_length() {
    let fixture = TestDir::new("search-prepared-path-length");
    fixture.dir("first");
    fixture.dir("later");
    fixture.file("first/shared", "");
    fixture.file("later/shared", "");
    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
    let reader = Reader::new("");
    let reader = test_reader(&index, fixture.path(), &reader, &probes);
    let mut batch = PrepBatch::new(index.lock().expect("lock index").walk_seeds());
    stage(
        &mut batch,
        &fixture.join("first"),
        "x".repeat(u16::MAX.into()),
        None,
    );
    stage(&mut batch, &fixture.join("later"), "later", None);
    assert_eq!(publish(&reader, &mut batch, &mut Vec::new()), 2);
    let index = index.lock().expect("lock index");
    assert_eq!(index.partial, Some("path-length"));
    assert_eq!(index.len(), 1);
    assert_eq!(index.path(0), "later/shared");
}

#[test]
fn search_prepared_publish_falls_back_after_epoch_change() {
    let fixture = TestDir::new("search-prepared-epoch");
    fixture.dir("branch/nested");
    fixture.file("branch/nested/needle", "");
    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
    let reader = Reader::new("");
    let reader = test_reader(&index, fixture.path(), &reader, &probes);
    let mut batch = PrepBatch::new(index.lock().expect("lock index").walk_seeds());
    let mut children = Vec::new();
    stage(&mut batch, fixture.path(), "", None);
    assert_eq!(publish(&reader, &mut batch, &mut children), 1);
    let branch = children.pop().expect("queued branch");
    let stale = branch.hint.expect("branch hint");

    let mut replaced = Index::new();
    replaced.epoch = stale.epoch.wrapping_add(1);
    assert!(replaced.push("other", true));
    assert!(replaced.push("branch", true));
    *index.lock().expect("lock index") = replaced;

    stage(&mut batch, &branch.dir, "branch", Some(stale));
    assert_eq!(publish(&reader, &mut batch, &mut children), 1);
    let nested = children.pop().expect("queued nested directory");
    let fresh = nested.hint.expect("nested hint");
    assert_ne!(fresh.epoch, stale.epoch);
    stage(&mut batch, &nested.dir, "branch/nested", Some(fresh));
    assert_eq!(publish(&reader, &mut batch, &mut children), 1);
    let index = index.lock().expect("lock index");
    assert_eq!(index.partial, None);
    assert_eq!(index.len(), 4);
    assert_eq!(index.path(2), "branch/nested");
    assert_eq!(index.path(3), "branch/nested/needle");
}

#[test]
fn search_staging_allocation_failure_keeps_completed_directory() {
    let fixture = TestDir::new("search-prepared-allocation");
    fixture.dir("first");
    fixture.file("first/kept", "");
    fixture.dir("failed/child-a");
    fixture.dir("failed/child-b");
    fixture.dir("later");
    fixture.file("later/skipped", "");

    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
    let reader = Reader::new("");
    let reader = test_reader(&index, fixture.path(), &reader, &probes);
    let mut batch = PrepBatch::new(index.lock().unwrap().walk_seeds());
    // Fail after one row and child were staged in the second directory.
    batch.fail_reserve_at_row = Some(2);
    let mut output = BatchOutput {
        reader: &reader,
        batch,
        children: Vec::new(),
        dirs: 0,
    };
    let mut pending = ["first", "failed", "later"]
        .into_iter()
        .map(|name| LocalQueued {
            dir: fixture.join(name),
            parent: None,
            hint: None,
        })
        .collect();
    output.scan(&mut pending, &mut Directory::default());

    assert_eq!(output.dirs, 1);
    assert!(output.children.is_empty());
    assert!(output.batch.is_empty());
    let index = index.lock().unwrap();
    assert_eq!(index.partial, Some("allocation"));
    assert_eq!(index.len(), 1);
    assert_eq!(index.path(0), "first/kept");
}
