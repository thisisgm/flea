use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn a_slow_pass_goes_to_threads_while_a_fast_one_stays_serial() {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    let d = TestDir::new("statelapsed");
    let mut l = Listing::new();
    for n in 0..16 {
        l.push(&format!("f{:02}", n), false);
    }
    // Fast: microseconds for all 16 rows, far under the 10 ms budget, so no thread spawns.
    let seen_fast: Arc<Mutex<HashSet<std::thread::ThreadId>>> =
        Arc::new(Mutex::new(HashSet::new()));
    let seen = Arc::clone(&seen_fast);
    let fast = move |name: &str, _: &mut NameBuffer| {
        seen.lock().unwrap().insert(std::thread::current().id());
        Meta {
            ino: None,
            birth: None,
            size: name[1..].parse().unwrap_or(0),
            mtime: 1,
            mode: 0o100644,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        }
    };
    let (metas, _) = stat_range_with(d.path(), &l, 0, 16, SLOW_PASS_MS, fast);
    assert_eq!((metas.len(), metas[0].size, metas[15].size), (16, 0, 15));
    assert_eq!(
        seen_fast.lock().unwrap().len(),
        1,
        "a fast pass must not pay for threads"
    );
    // Slow: one 25 ms row already spends the budget, so the remainder goes across threads.
    let seen_slow: Arc<Mutex<HashSet<std::thread::ThreadId>>> =
        Arc::new(Mutex::new(HashSet::new()));
    let seen = Arc::clone(&seen_slow);
    let slow = move |name: &str, _: &mut NameBuffer| {
        seen.lock().unwrap().insert(std::thread::current().id());
        std::thread::sleep(std::time::Duration::from_millis(25));
        Meta {
            ino: None,
            birth: None,
            size: name[1..].parse().unwrap_or(0),
            mtime: 1,
            mode: 0o100644,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        }
    };
    let (metas, _) = stat_range_with(d.path(), &l, 0, 16, SLOW_PASS_MS, slow);
    assert_eq!((metas.len(), metas[0].size, metas[15].size), (16, 0, 15));
    assert!(
        seen_slow.lock().unwrap().len() > 1,
        "a slow pass must share the remainder across threads"
    );
}

#[test]
fn a_fast_metadata_pass_starts_no_threads_while_a_slow_one_threads() {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    let mut l = Listing::new();
    for n in 0..25 {
        l.push(&format!("f{:02}", n), false);
    }
    let caller = std::thread::current().id();
    let seen_fast: Arc<Mutex<HashSet<std::thread::ThreadId>>> =
        Arc::new(Mutex::new(HashSet::new()));
    let seen = Arc::clone(&seen_fast);
    let (stats, _) = stat_all_with(&l, move |_: usize, _: &str, _: &mut NameBuffer| {
        seen.lock().unwrap().insert(std::thread::current().id());
        Stat { size: 1, mtime: 2 }
    });
    assert_eq!(stats.len(), 25);
    let fast = seen_fast.lock().unwrap();
    assert_eq!(fast.len(), 1, "a fast metadata pass must not start threads");
    assert!(
        fast.contains(&caller),
        "a fast metadata pass stays on the calling thread"
    );
    let seen_slow: Arc<Mutex<HashSet<std::thread::ThreadId>>> =
        Arc::new(Mutex::new(HashSet::new()));
    let seen = Arc::clone(&seen_slow);
    let calls = AtomicUsize::new(0);
    let (stats, _) = stat_all_with(&l, move |_: usize, _: &str, _: &mut NameBuffer| {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        seen.lock().unwrap().insert(std::thread::current().id());
        Stat { size: 1, mtime: 2 }
    });
    assert_eq!(stats.len(), 25);
    assert!(
        seen_slow.lock().unwrap().len() > 1,
        "a slow metadata pass shares its remainder across threads"
    );
}

#[test]
fn a_slow_vfat_pass_stays_serial_while_a_slow_local_pass_threads() {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    let d = TestDir::new("statfatserial");
    // Sample mountinfo: the stick is vfat on 8:17, the card exfat on 8:33, the nas nfs on 0:45.
    let body = "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw\n31 1 8:33 / /media/card rw - exfat /dev/sdc1 rw\n32 1 0:45 / /media/nas rw - nfs nas:/share rw\n";
    let mk = |dev: u64| {
        let mut l = Listing::new();
        for n in 0..16 {
            l.push(&format!("f{:02}", n), false);
        }
        l.base_dev = dev;
        l.threaded_cached_with(body);
        l
    };
    let run = |dev: u64| {
        let seen: Arc<Mutex<HashSet<std::thread::ThreadId>>> = Arc::new(Mutex::new(HashSet::new()));
        let slow = {
            let seen = Arc::clone(&seen);
            move |name: &str, _: &mut NameBuffer| {
                seen.lock().unwrap().insert(std::thread::current().id());
                std::thread::sleep(std::time::Duration::from_millis(25));
                Meta {
                    ino: None,
                    birth: None,
                    size: name[1..].parse().unwrap_or(0),
                    mtime: 1,
                    mode: 0o100644,
                    target_is_dir: false,
                    target: String::new(),
                    dev: 0,
                    watch: None,
                }
            }
        };
        let (metas, _) = stat_range_with(d.path(), &mk(dev), 0, 16, SLOW_PASS_MS, slow);
        assert_eq!((metas.len(), metas[0].size, metas[15].size), (16, 0, 15));
        seen.lock().unwrap().len()
    };
    assert_eq!(run(0x811), 1, "a slow vfat pass must not pay for threads");
    assert_eq!(run(0x821), 1, "a slow exfat pass must not pay for threads");
    assert!(run(0x801) > 1, "a slow ext4 pass keeps today's threads");
    assert!(run(45) > 1, "a slow nfs pass keeps today's threads");
}

#[test]
fn a_sorted_gio_listing_reads_cached_figures_with_no_stat() {
    // Rows name files absent from the test dir at first, so any stat would answer zeroes.
    let d = TestDir::new("gio-sort-cached");
    let text = "smb://h/share/b.txt\t30\t(regular)\ttime::modified=300\nsmb://h/share/a.txt\t10\t(regular)\ttime::modified=100\nsmb://h/share/c.txt\t20\t(regular)\ttime::modified=200\n";
    let build = || {
        crate::backend::gvfslist::build_listing(text, false, d.path().to_str().unwrap()).unwrap()
    };
    let (stats, _) = stat_all_with(&build(), |_: usize, _: &str, _: &mut NameBuffer| {
        panic!("a cached sort must not stat")
    });
    assert_eq!(
        stats.iter().map(|s| (s.size, s.mtime)).collect::<Vec<_>>(),
        [(30, 300), (10, 100), (20, 200)]
    );
    // The store has no creation time, so a real file under a cached row's name is never asked for one.
    d.file("b.txt", "x");
    assert_eq!(stat_all_btime(d.path(), &build()).0, [None; 3]);
    for by in [
        crate::backend::sort::SortBy::Size,
        crate::backend::sort::SortBy::Mtime,
    ] {
        let mut l = build();
        crate::backend::metasort::sort_by_stat(&mut l, d.path(), by, false, false);
        assert_eq!(
            (0..l.len()).map(|i| l.name(i)).collect::<Vec<_>>(),
            ["a.txt", "c.txt", "b.txt"]
        );
        // The spans moved, so each row's figures must still be its own name's.
        let figures: Vec<(u64, i64)> = (0..l.len())
            .map(|i| l.gio_for(i).map(|g| (g.size, g.mtime)).unwrap_or_default())
            .collect();
        assert_eq!(
            figures,
            [(10, 100), (20, 200), (30, 300)],
            "the offset key follows its row through the sort"
        );
    }
}

#[test]
fn a_prefetched_listing_answers_without_any_stat() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let d = TestDir::new("statcached");
    let text = "smb://h/share/a.txt\t10\t(regular)\ttime::modified=1790537811 unix::mode=33216\nsmb://h/share/sub\t4096\t(directory)\ttime::modified=1790537811 unix::mode=16832\nsmb://h/share/link\t5\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=a.txt time::modified=1790537811 unix::mode=41471\n";
    let l =
        crate::backend::gvfslist::build_listing(text, false, d.path().to_str().unwrap()).unwrap();
    let calls = AtomicUsize::new(0);
    let (metas, _) = stat_range_with(
        d.path(),
        &l,
        0,
        3,
        SLOW_PASS_MS,
        |_: &str, _: &mut NameBuffer| {
            calls.fetch_add(1, Ordering::SeqCst);
            zeroes()
        },
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "no cached row may reach the stat function"
    );
    assert_eq!((metas[0].size, metas[0].mode), (10, 0o100700));
    assert_eq!((metas[1].size, metas[1].mode), (4096, 0o40700));
    let dev = std::os::unix::fs::MetadataExt::dev(&std::fs::metadata(d.path()).unwrap());
    assert_eq!(
        (metas[2].target.as_str(), metas[2].dev),
        ("a.txt", dev),
        "the directory's own device, stat'ed here"
    );
    let all_calls = AtomicUsize::new(0);
    let (stats, _) = stat_all_with(&l, |_: usize, _: &str, _: &mut NameBuffer| {
        all_calls.fetch_add(1, Ordering::SeqCst);
        Stat { size: 0, mtime: 0 }
    });
    assert_eq!(
        all_calls.load(Ordering::SeqCst),
        0,
        "the size/date pass must read the cache too"
    );
    assert_eq!((stats.len(), stats[0].size, stats[1].size), (3, 10, 4096));
}

#[test]
fn window_rows_move_only_the_window_and_stat_the_same() {
    let d = TestDir::new("windowrows");
    d.file("a.txt", "a");
    std::fs::write(d.join("b.txt"), "bb").unwrap();
    let mut l = Listing::new();
    l.push("a.txt", false);
    l.push("b.txt", false);
    l.push("c.txt", false);
    let rows = window_rows(&l, 1, 1);
    assert_eq!(
        rows.len(),
        1,
        "a remote worker moves one window, never the arena"
    );
    assert_eq!(rows[0].name, "b.txt");
    assert!(rows[0].cached.is_none(), "a readdir row carries no cache");
    let (range, _) = stat_range(d.path(), &l, 0, 3);
    let (moved, _) = stat_window_rows(d.path(), &window_rows(&l, 0, 3), true);
    assert_eq!(moved.len(), range.len());
    for (m, r) in moved.iter().zip(range.iter()) {
        assert_eq!(
            (m.size, m.mtime, m.mode),
            (r.size, r.mtime, r.mode),
            "the moved rows stat the same"
        );
    }
    assert_eq!((moved[0].size, moved[1].size), (1, 2));
    assert_eq!(
        (moved[2].size, moved[2].mode),
        (0, 0),
        "a vanished row still reports zeroes"
    );
}

// A slow window goes to threads past SLOW_PASS_MS, a fast one stays serial, and a gated-off one never threads.
#[test]
fn a_slow_window_threads_while_a_fast_one_and_a_gated_one_stay_serial() {
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};
    let rows: Vec<WindowRow> = (0..16)
        .map(|n| WindowRow {
            name: format!("f{:02}", n),
            defer_links: false,
            cached: None,
        })
        .collect();
    let run = |threaded: bool, sleep_ms: u64| {
        let holds: Arc<Mutex<HashSet<std::thread::ThreadId>>> =
            Arc::new(Mutex::new(HashSet::new()));
        let seen = Arc::clone(&holds);
        let stub = move |row: &WindowRow, _: &mut NameBuffer| {
            seen.lock().unwrap().insert(std::thread::current().id());
            std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
            Meta {
                ino: None,
                birth: None,
                size: row.name[1..].parse().unwrap_or(0),
                mtime: 1,
                mode: 0o100644,
                target_is_dir: false,
                target: String::new(),
                dev: 0,
                watch: None,
            }
        };
        let (metas, _) = stat_window_rows_with(&rows, SLOW_PASS_MS, threaded, stub);
        assert_eq!((metas.len(), metas[0].size, metas[15].size), (16, 0, 15));
        holds.lock().unwrap().len()
    };
    assert_eq!(run(true, 0), 1, "a fast window must not pay for threads");
    assert!(
        run(true, 25) > 1,
        "a slow window must share the remainder across threads"
    );
    assert_eq!(
        run(false, 25),
        1,
        "a gated-off window stays serial however slow"
    );
}

#[test]
fn window_rows_answer_a_cached_row_from_its_snapshot() {
    let d = TestDir::new("windowcached");
    let text = "smb://h/share/a.txt\t10\t(regular)\ttime::modified=300 unix::mode=33188\n";
    let l =
        crate::backend::gvfslist::build_listing(text, false, d.path().to_str().unwrap()).unwrap();
    let rows = window_rows(&l, 0, 1);
    assert!(
        rows[0].cached.is_some(),
        "a gio row rides to the worker in the snapshot"
    );
    let (metas, _) = stat_window_rows(d.path(), &rows, true);
    assert_eq!(
        (metas[0].size, metas[0].mtime, metas[0].mode),
        (10, 300, 33188)
    );
}

#[test]
fn early_threads_skips_empty_and_cached_and_reuses_mount_table_cache() {
    let d = TestDir::new("meta-mount-cache");
    d.file("a.txt", "a");
    d.file("b.txt", "bb");
    let empty = Listing::new();
    let mut one = Listing::new();
    one.push("a.txt", false);
    let mut two = Listing::new();
    two.push("a.txt", false);
    two.push("b.txt", false);
    let gio = crate::backend::gvfslist::build_listing(
        "smb://h/share/a.txt\t1\t(regular)\ttime::modified=1\nsmb://h/share/b.txt\t2\t(regular)\ttime::modified=2\n",
        false,
        d.path().to_str().unwrap(),
    )
    .unwrap();
    let path = d.path().to_path_buf();
    let (skip_reads, single_reads, batch_reads, group_reads) = std::thread::spawn(move || {
        crate::backend::mountinfo::test_reset();
        let _ = stat_all(&path, &empty);
        let _ = stat_all(&path, &gio);
        let _ = stat_all_btime(&path, &empty);
        let _ = stat_all_btime(&path, &gio);
        let _ = stat_groups((&path, &empty), &[(path.as_path(), &empty), (path.as_path(), &gio)]);
        let skip = crate::backend::mountinfo::test_reads();

        // Even a single regular entry can be a file bind mount.
        let _ = stat_all(&path, &one);
        let _ = stat_all_btime(&path, &one);
        let single = crate::backend::mountinfo::test_reads();

        for _ in 0..20 {
            let _ = stat_all(&path, &two);
            let _ = stat_all_btime(&path, &two);
        }
        let batch = crate::backend::mountinfo::test_reads();

        for _ in 0..10 {
            let _ = stat_groups((&path, &two), &[(path.as_path(), &two), (path.as_path(), &two)]);
        }
        let grouped = crate::backend::mountinfo::test_reads();
        (skip, single, batch, grouped)
    })
    .join()
    .unwrap();
    assert_eq!(skip_reads, 0, "empty and gio-cached listings must not read mountinfo");
    assert_eq!(single_reads, 1, "a single file needs one cached lookup for a bind mount");
    assert_eq!(batch_reads, 1, "sorting many small local folders must reuse the cached mount table");
    assert_eq!(group_reads, 1, "group passes must reuse the same cached mount table");
}
