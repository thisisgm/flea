use super::*;
use crate::backend::testdir::TestDir;
use std::collections::HashSet;
use std::time::Duration;

fn fixture() -> TestDir {
    let fixture = TestDir::new("search-walk-batches");
    // Cross the early flush threshold at the root and keep its children independently runnable.
    for entry in 0..EARLY_ROWS {
        fixture.file(&format!("root-{entry:05}"), "");
    }
    for branch in 0..(BATCH_DIRS * 4) {
        fixture.dir(&format!("branch-{branch:02}/nested"));
        fixture.file(&format!("branch-{branch:02}/nested/needle"), "");
    }
    fixture
}

#[test]
fn search_batched_walk_preserves_parent_order_and_worker_parity() {
    let fixture = fixture();
    let root = fixture.path();
    let run = |workers| {
        let index = Mutex::new(Index::new());
        let probes = WalkProbes::new();
        let dirs = walk_workers(
            &index,
            root,
            false,
            &Reader::new(""),
            &probes,
            vec![(root.to_path_buf(), None)],
            workers,
        );
        let index = index.into_inner().unwrap();
        assert_eq!(dirs, BATCH_DIRS * 8 + 1);
        assert_eq!(index.partial, None);
        let mut rows = HashSet::new();
        for row in 0..index.len() {
            let path = index.path(row);
            if let Some((parent, _)) = path.rsplit_once('/') {
                assert!(rows.contains(&(parent.to_owned(), true)), "{path}");
            }
            assert!(rows.insert((path, index.is_dir(row))));
        }
        rows
    };
    assert_eq!(run(1), run(4));
}

#[test]
fn search_batched_walk_discards_scanned_rows_on_cancel() {
    let fixture = fixture();
    let root = fixture.path();
    let probes = WalkProbes::new();
    let index = Mutex::new(Index::new());
    let reader = Reader::new("");
    let pending = super::super::open_directory(
        &index,
        root,
        root,
        None,
        false,
        true,
        &reader,
        &probes,
        || {},
    )
    .unwrap();
    let held_name = pending[1].0.file_name().unwrap().to_str().unwrap();
    let (parked, release) = probes.test_hold_walk_late_in(held_name);
    std::thread::scope(|scope| {
        let worker =
            scope.spawn(|| walk_workers(&index, root, false, &reader, &probes, pending, 1));
        parked.recv_timeout(Duration::from_secs(10)).unwrap();
        probes.cancel.store(true, Ordering::Relaxed);
        release.send(()).unwrap();
        assert_eq!(worker.join().unwrap(), 0);
    });
    assert_eq!(
        index.into_inner().unwrap().len(),
        EARLY_ROWS + BATCH_DIRS * 4
    );
}
