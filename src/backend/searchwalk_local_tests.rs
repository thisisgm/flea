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

#[test]
fn search_batched_remote_walk_visits_visible_children_once() {
    let fixture = TestDir::new("search-walk-remote-children");
    fixture.dir("nas/child/nested");
    fixture.dir("nas/.dotdir");
    fixture.dir("nas/ruled");
    fixture.file("nas/.dotdir/secret", "");
    fixture.file("nas/ruled/secret", "");
    fixture.file("nas/.hidden", "ruled\n");
    fixture.file("nas/top", "");
    fixture.file("nas/child/nested/needle", "");
    std::os::unix::fs::symlink("child", fixture.join("nas/link")).unwrap();

    let nas = fixture.join("nas");
    let body = format!("1 0 0:1 / {} rw - nfs server:/share rw\n", nas.display());
    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
    let dirs = walk_workers(
        &index,
        fixture.path(),
        false,
        &Reader::new(&body),
        &probes,
        vec![(nas, None)],
        1,
    );

    assert_eq!(dirs, 3);
    assert_eq!(probes.opened.load(Ordering::Relaxed), dirs);
    assert_eq!(probes.remote_reads.load(Ordering::Relaxed), dirs);
    let index = index.into_inner().unwrap();
    assert_eq!(index.partial, None);
    let mut rows = (0..index.len())
        .map(|row| index.result(row))
        .collect::<Vec<_>>();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            ("nas/child".to_owned(), true, false),
            ("nas/child/nested".to_owned(), true, false),
            ("nas/child/nested/needle".to_owned(), false, false),
            ("nas/link".to_owned(), false, false),
            ("nas/top".to_owned(), false, false),
        ]
    );
}

fn parity_fixture() -> TestDir {
    let d = TestDir::new("search-parallel-prep-parity");
    d.dir("empty_top");
    d.dir("nested/empty_leaf");
    d.dir("caf\u{00e9}_dir/empty_unicode");
    d.dir(".hidden_dir");
    d.dir("ruled_dir");
    d.file(".env", "");
    d.file(".hidden_dir/secret.txt", "");
    d.file(".hidden", "ruled_out.txt\nruled_dir\n");
    d.file("ruled_out.txt", "");
    d.file("ruled_dir/inside.txt", "");
    d.file("UPPER_MixEd.Rs", "");
    d.file("caf\u{00e9}_dir/na\u{00ef}ve_report.md", "");
    d.file("caf\u{00e9}_dir/r\u{00e9}sum\u{00e9}.pdf", "");
    d.dir("\u{65e5}\u{672c}\u{8a9e}/sub");
    d.file("\u{65e5}\u{672c}\u{8a9e}/sub/caf\u{00e9}.txt", "");
    for branch in 0..(BATCH_DIRS * 2 + 5) {
        let dir = format!("pkg_{branch:02}/sub");
        d.dir(&dir);
        for shared in ["Cargo.toml", "README.md", "shared.rs", "caf\u{00e9}.txt"] {
            d.file(&format!("{dir}/{shared}"), "");
        }
        d.file(&format!("{dir}/unique_{branch:03}.txt"), "");
        d.file(&format!("{dir}/.dot_{branch:02}"), "");
    }
    d
}

fn reference_walk(root: &Path, hidden: bool) -> Index {
    let mut index = Index::new();
    let mut stack = vec![std::path::PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let full = if rel.as_os_str().is_empty() {
            root.to_path_buf()
        } else {
            root.join(&rel)
        };
        let read = crate::backend::searchread::read(&full).unwrap();
        assert!(index.push_entries(rel.as_os_str(), read.visible_entries(hidden)));
        for (name, flags) in read.visible_entries(hidden) {
            if flags.is_dir() {
                stack.push(rel.join(name));
            }
        }
    }
    index.finish();
    index
}

fn index_rows(index: &Index) -> HashSet<(String, bool, bool)> {
    (0..index.len()).map(|row| index.result(row)).collect()
}

fn ranked_query(index: &Index, query: &str) -> Vec<(String, bool, bool)> {
    use crate::backend::searchindex::{rank_cmp, score_cached, QueryScratch, Rows};
    use crate::backend::searchmatch::Matcher;
    let matcher = Matcher::new(query);
    let mut hits = score_cached(
        &matcher,
        Rows::All(index.len()),
        index,
        &mut QueryScratch::default(),
    );
    hits.sort_by(|a, b| rank_cmp(index, a, b));
    hits.into_iter()
        .map(|(_, row)| index.result(row as usize))
        .collect()
}

#[test]
fn search_parallel_prep_matches_sequential_index_and_queries() {
    let d = parity_fixture();
    let root = d.path();
    let queries = [
        "Cargo.toml",
        "upper_mixed",
        "shared",
        "caf\u{00e9}",
        "na\u{00ef}ve",
        "\u{65e5}\u{672c}\u{8a9e}",
        "ruled_out",
        ".env",
        "empty_leaf",
        "zzzz_absent_query",
    ];
    for hidden in [false, true] {
        let expected = reference_walk(root, hidden);
        let expected_rows = index_rows(&expected);
        for workers in [1, 4] {
            let index = Mutex::new(Index::new());
            let probes = WalkProbes::new();
            let _dirs = walk_workers(
                &index,
                root,
                hidden,
                &Reader::new(""),
                &probes,
                vec![(root.to_path_buf(), None)],
                workers,
            );
            let mut index = index.into_inner().unwrap();
            index.finish();
            assert_eq!(index.partial, None);
            assert_eq!(
                index.len(),
                expected.len(),
                "hidden={hidden} workers={workers}"
            );
            assert_eq!(
                index_rows(&index),
                expected_rows,
                "row set mismatch hidden={hidden} workers={workers}"
            );
            for query in queries {
                assert_eq!(
                    ranked_query(&index, query),
                    ranked_query(&expected, query),
                    "query {query:?} mismatch hidden={hidden} workers={workers}"
                );
            }
        }
    }
}

#[test]
fn search_parallel_prep_mid_walk_cancel_preserves_index_invariants() {
    let d = parity_fixture();
    let root = d.path();
    let index = Mutex::new(Index::new());
    let probes = WalkProbes::new();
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
    let (parked, release) = probes.test_hold_walk_late_in("pkg_05");
    std::thread::scope(|scope| {
        let walk = scope.spawn(|| walk_workers(&index, root, false, &reader, &probes, pending, 4));
        parked.recv_timeout(Duration::from_secs(10)).unwrap();
        probes.cancel.store(true, Ordering::Relaxed);
        release.send(()).unwrap();
        let _ = walk.join().unwrap();
    });
    let mut index = index.into_inner().unwrap();
    index.finish();
    let full = reference_walk(root, false);
    assert!(index.len() < full.len());
    let mut seen = HashSet::new();
    for row in 0..index.len() {
        let (path, is_dir, _) = index.result(row);
        assert!(!path.starts_with("pkg_05/"), "parked row published: {path}");
        if let Some((parent, _)) = path.rsplit_once('/') {
            assert!(
                seen.contains(&(parent.to_owned(), true)),
                "missing parent for {path}"
            );
        }
        assert!(seen.insert((path, is_dir)), "duplicate row after cancel");
    }
    let rows = index_rows(&index);
    let expected: Vec<_> = ranked_query(&full, "Cargo.toml")
        .into_iter()
        .filter(|row| rows.contains(row))
        .collect();
    assert_eq!(ranked_query(&index, "Cargo.toml"), expected);
    assert_eq!(
        ranked_query(&index, "pkg_05").first(),
        Some(&("pkg_05".to_owned(), true, false))
    );
}
