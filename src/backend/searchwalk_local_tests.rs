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

#[test]
fn search_batched_walk_publishes_local_rows_before_remote_read() {
    let fixture = TestDir::new("search-walk-mixed-batch");
    for name in ["local-a", "local-b", "nas"] {
        fixture.dir(name);
        fixture.file(&format!("{name}/needle"), "");
    }
    let mut index = Index::new();
    for row in 0..EARLY_ROWS {
        assert!(index.push(format!("indexed-{row:05}"), false));
    }
    for name in ["local-a", "local-b", "nas"] {
        assert!(index.push(name, true));
    }
    let first_new_row = index.len();
    let probes = WalkProbes::new();
    probes.indexed.store(first_new_row, Ordering::Relaxed);
    let index = Mutex::new(index);
    let body = format!(
        "1 0 0:1 / {} rw - nfs server:/share rw\n",
        fixture.join("nas").display()
    );
    let reader = Reader::new(&body);
    let pending = ["local-a", "local-b", "nas"]
        .map(|name| (fixture.join(name), Some(None)))
        .to_vec();
    let (parked, release) = probes.test_hold_scan_in("nas", 1);

    std::thread::scope(|scope| {
        let worker = scope
            .spawn(|| walk_workers(&index, fixture.path(), false, &reader, &probes, pending, 1));
        let paths = parked.recv_timeout(Duration::from_secs(10)).map(|()| {
            let index = index.lock().unwrap();
            (first_new_row..index.len())
                .map(|row| index.path(row))
                .collect::<Vec<_>>()
        });
        drop(release);
        assert_eq!(paths.unwrap(), ["local-a/needle", "local-b/needle"]);
        assert_eq!(worker.join().unwrap(), 3);
    });
    let index = index.into_inner().unwrap();
    assert_eq!(index.len(), first_new_row + 3);
    assert_eq!(index.path(first_new_row + 2), "nas/needle");
    assert_eq!(index.partial, None);
}
