//! Counted regression tests for sshfs folder refill and Pace-bounded remote passes.
use super::*;
use crate::backend::iomount::{self, Pace};
use crate::backend::testdir::TestDir;
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

fn fake_meta(size: u64) -> Meta {
    Meta {
        ino: Some(size + 1),
        birth: None,
        size,
        mtime: 100,
        mode: S_IFREG | 0o644,
        target_is_dir: false,
        target: String::new(),
        dev: 7,
        watch: None,
    }
}

fn plain_rows(n: usize) -> Vec<WindowRow> {
    (0..n)
        .map(|i| WindowRow {
            name: format!("f{i:03}.txt"),
            defer_links: false,
            cached: None,
        })
        .collect()
}

fn idx(row: &WindowRow) -> u64 {
    row.name[1..4].parse().unwrap()
}

fn run_win(
    rows: &[WindowRow],
    threaded: bool,
    read_ms: Option<f64>,
    slow_ms: f64,
    stat: impl Fn(&WindowRow, &mut NameBuffer) -> (Meta, f64) + Sync,
    refill: impl FnOnce(&Path) -> bool,
) -> (Vec<Meta>, f64, bool) {
    stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        rows,
        threaded,
        read_ms,
        rows.len(),
        slow_ms,
        5_000.0,
        None,
        stat,
        refill,
    )
}

#[test]
fn sshfs_window_refill_policy_is_counted() {
    let rows = plain_rows(60);
    let warm = AtomicBool::new(false);
    let refills = Cell::new(0usize);
    let (metas, _, failed) = run_win(
        &rows,
        true,
        Some(150.0),
        SLOW_PASS_MS,
        |r, _| (fake_meta(idx(r)), if warm.load(Ordering::Acquire) { 0.05 } else { 40.0 }),
        |_| {
            refills.set(refills.get() + 1);
            warm.store(true, Ordering::Release);
            true
        },
    );
    assert_eq!((refills.get(), failed, metas.len(), metas[0].size, metas[59].size), (1, false, 60, 0, 59));

    for (count, first_ms, read_ms, why) in [
        (60, 0.1, Some(150.0), "fast first row"),
        (4, 40.0, Some(300.0), "small window cheaper than read_ms"),
        (60, 40.0, None, "unknown read_ms"),
        (60, 150.0, Some(2_500.0), "folder read >= half of 5 s limit"),
        (60, 150.0, Some(5_800.0), "100k folder read over 5 s limit"),
        (0, 40.0, Some(100.0), "empty window"),
        (1, 40.0, Some(100.0), "single-row partial window"),
    ] {
        let rows = plain_rows(count);
        let n = Cell::new(0usize);
        let (out, _, failed) = run_win(
            &rows,
            false,
            read_ms,
            SLOW_PASS_MS,
            |r, _| (fake_meta(idx(r)), first_ms),
            |_| {
                n.set(n.get() + 1);
                true
            },
        );
        assert_eq!((n.get(), failed, out.len()), (0, false, count), "{why}");
    }
}

#[test]
fn unhelpful_refill_on_cache_no_marks_failed_and_skips_next_window() {
    let rows = plain_rows(60);
    let refills = Cell::new(0usize);
    let (_, _, failed) = run_win(
        &rows,
        false,
        Some(150.0),
        SLOW_PASS_MS,
        |r, _| (fake_meta(idx(r)), 40.0),
        |_| {
            refills.set(refills.get() + 1);
            true
        },
    );
    assert_eq!((refills.get(), failed), (1, true));
    let (_, _, failed2) = run_win(
        &rows,
        false,
        None,
        SLOW_PASS_MS,
        |r, _| (fake_meta(idx(r)), 40.0),
        |_| {
            refills.set(refills.get() + 1);
            true
        },
    );
    assert_eq!((refills.get(), failed2), (1, false));

    // A failed refill leaves cache=no unset so a transient open error does not disable refill forever.
    let (_, _, err_failed) = run_win(&rows, false, Some(150.0), SLOW_PASS_MS, |r, _| (fake_meta(idx(r)), 40.0), |_| false);
    assert!(!err_failed);

    // After the check row, a slow flat folder still hands its remainder to the threaded pass.
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    let (_, _, failed3) = run_win(
        &plain_rows(32),
        true,
        Some(150.0),
        0.0,
        |r, _| {
            seen.lock().unwrap().insert(std::thread::current().id());
            (fake_meta(idx(r)), 40.0)
        },
        |_| true,
    );
    assert!(failed3 && seen.into_inner().unwrap().len() > 1);
}

#[test]
fn local_folder_window_causes_no_folder_read() {
    let dir = TestDir::new("local-no-refill");
    for i in 0..10 {
        std::fs::write(dir.path().join(format!("f{i:02}.txt")), "abc").unwrap();
    }
    let (listing, _) = crate::backend::scan::scan(dir.path().to_str().unwrap(), false).unwrap();
    let (events, _rx) = crate::backend::events::channel();
    let mut state = crate::backend::state::State::new(crate::backend::dirsizeworker::Worker::new(events));
    state.base = dir.path().to_path_buf();
    state.listing = listing;
    super::super::remote::reset_refill_calls();
    let (metas, _) = crate::backend::windowreq::window_metas(&mut state, 0, 10).unwrap();
    assert_eq!((metas.len(), super::super::remote::refill_calls()), (10, 0));
}

#[test]
fn sort_read_all_refills_once_respects_half_limit_and_skips_cache_no_or_subfolders() {
    let make = |read_ms| {
        let mut l = Listing::new();
        l.read_ms = read_ms;
        for i in 0..40 {
            l.push(&format!("f{i:03}.txt"), false);
        }
        l
    };
    let run_sort = |l: &Listing, ms_fn: &(dyn Fn() -> f64 + Sync), refill: &mut dyn FnMut(&Path) -> bool| {
        super::super::remote::read_all_sshfs_with(
            Path::new("/mnt/ssh"),
            l,
            Stat { size: 0, mtime: 0 },
            l.read_ms,
            15_000.0,
            None,
            |i, _, _| (Stat { size: i as u64, mtime: 1 }, ms_fn()),
            refill,
        )
    };
    // 3 s folder read is over half of 5 s window limit, but under half of 15 s sort limit -> refills once.
    let listing = make(Some(3_000.0));
    let warm = AtomicBool::new(false);
    let refills = AtomicUsize::new(0);
    let (stats, _) = run_sort(
        &listing,
        &|| if warm.load(Ordering::Acquire) { 0.05 } else { 150.0 },
        &mut |_| {
            refills.fetch_add(1, Ordering::Relaxed);
            warm.store(true, Ordering::Release);
            true
        },
    );
    assert_eq!((refills.load(Ordering::Relaxed), listing.refill_skipped()), (1, false));
    assert_eq!((stats.len(), stats[0].size, stats[39].size), (40, 0, 39));

    // Folder read >= 7.5 s (half of 15 s sort limit) -> zero refills even when 39 * 250 ms > 7.5 s.
    let huge = make(Some(7_500.0));
    let huge_refills = AtomicUsize::new(0);
    let _ = run_sort(&huge, &|| 250.0, &mut |_| {
        huge_refills.fetch_add(1, Ordering::Relaxed);
        true
    });
    assert_eq!(huge_refills.load(Ordering::Relaxed), 0);

    // Mixed flat + subfolder listing must not refill base or falsely mark cache=no on subfolder rows.
    let mut mixed = Listing::new();
    mixed.read_ms = Some(100.0);
    mixed.push("top.txt", false);
    for i in 0..10 {
        mixed.push(&format!("sub/f{i:02}.txt"), false);
    }
    let mixed_refills = AtomicUsize::new(0);
    let (mixed_stats, _) = run_sort(&mixed, &|| 40.0, &mut |_| {
        mixed_refills.fetch_add(1, Ordering::Relaxed);
        true
    });
    assert_eq!((mixed_refills.load(Ordering::Relaxed), mixed.refill_skipped(), mixed_stats.len()), (0, false, 11));

    // cache=no marks listing so second sort does zero refills.
    let nocache = make(Some(100.0));
    let n2 = AtomicUsize::new(0);
    for _ in 0..2 {
        let _ = run_sort(&nocache, &|| 40.0, &mut |_| {
            n2.fetch_add(1, Ordering::Relaxed);
            true
        });
    }
    assert_eq!((n2.load(Ordering::Relaxed), nocache.refill_skipped()), (1, true));
}

#[test]
fn search_rows_refill_one_shared_folder_including_non_utf8_and_never_several() {
    let raw_dir = flea::bytename::path_text(Path::new(OsStr::from_bytes(b"dir_\xff_raw")));
    let rows = |names: &[&str]| -> Vec<WindowRow> {
        names
            .iter()
            .flat_map(|folder| (0..10).map(move |i| format!("{folder}/f{i:02}.txt")))
            .map(|name| WindowRow { name, defer_links: true, cached: None })
            .collect()
    };
    let expected_raw = PathBuf::from("/mnt/ssh").join(OsStr::from_bytes(b"dir_\xff_raw"));
    for (names, read) in [
        (&["big"][..], vec![PathBuf::from("/mnt/ssh/big")]),
        (&[raw_dir.as_ref()][..], vec![expected_raw]),
        (&["a", "b"][..], vec![]),
    ] {
        let dirs = RefCell::new(Vec::new());
        let threads = std::sync::Mutex::new(std::collections::HashSet::new());
        let (metas, _, _) = run_win(
            &rows(names),
            true,
            Some(200.0),
            0.0,
            |_, _| {
                threads.lock().unwrap().insert(std::thread::current().id());
                (fake_meta(1), 40.0)
            },
            |dir| {
                dirs.borrow_mut().push(dir.to_path_buf());
                true
            },
        );
        assert_eq!(metas.len(), names.len() * 10);
        assert_eq!(dirs.into_inner(), read);
        assert!(threads.into_inner().unwrap().len() > 1, "{names:?} reads side by side");
    }
}

#[test]
fn stopped_pace_reads_no_further_row_in_window_sort_and_drain_dir() {
    let pace = Pace::test_with(false, Duration::from_secs(5));
    let count = AtomicUsize::new(0);
    let (stopped_metas, _, _) = stat_window_rows_sshfs_with(
        Path::new("/mnt/nfs"),
        &plain_rows(5),
        false,
        None,
        5,
        SLOW_PASS_MS,
        5_000.0,
        Some(&pace),
        |_, _| {
            let n = count.fetch_add(1, Ordering::Relaxed);
            if n == 1 {
                pace.stop_for_test();
            }
            (fake_meta(n as u64), 0.1)
        },
        |_| panic!("non-sshfs never refills"),
    );
    assert_eq!((stopped_metas.len(), count.load(Ordering::Relaxed), stopped_metas[2].mode), (5, 2, 0));

    // Abandoned during slow row 0 must not start refill or read row 1.
    let pace2 = Pace::test_with(true, Duration::from_secs(5));
    let refills = Cell::new(0usize);
    let reads = AtomicUsize::new(0);
    let (out2, _, failed2) = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &plain_rows(20),
        true,
        Some(100.0),
        20,
        0.0,
        5_000.0,
        Some(&pace2),
        |_, _| {
            reads.fetch_add(1, Ordering::Relaxed);
            pace2.stop_for_test();
            (fake_meta(1), 40.0)
        },
        |_| {
            refills.set(refills.get() + 1);
            true
        },
    );
    assert_eq!((out2.len(), reads.load(Ordering::Relaxed), refills.get(), failed2), (20, 1, 0, false));

    // Pre-stopped sort pass reads zero rows and does zero refills.
    let mut listing = Listing::new();
    listing.read_ms = Some(100.0);
    for i in 0..8 {
        listing.push(&format!("f{i:02}.txt"), false);
    }
    let sort_reads = AtomicUsize::new(0);
    let (stats, _) = super::super::remote::read_all_sshfs_with(
        Path::new("/mnt/ssh"),
        &listing,
        Stat { size: 0, mtime: 0 },
        listing.read_ms,
        15_000.0,
        Some(&pace2),
        |_, _, _| {
            sort_reads.fetch_add(1, Ordering::Relaxed);
            (Stat { size: 9, mtime: 9 }, 40.0)
        },
        |_| panic!("pre-stopped sort must not refill"),
    );
    assert_eq!((stats.len(), sort_reads.load(Ordering::Relaxed)), (8, 0));

    // Safe drain_dir handles real dirs (including non-UTF8), missing dirs, and stopped pace.
    let dir = TestDir::new("drain-dir-safe");
    std::fs::write(dir.path().join(OsStr::from_bytes(b"bad_\xff_name")), b"x").unwrap();
    let live_pace = Pace::test_with(true, Duration::from_secs(5));
    assert!(super::super::remote::drain_dir(dir.path(), Some(&live_pace)));
    assert!(!super::super::remote::drain_dir(&dir.path().join("missing"), Some(&live_pace)));
    live_pace.stop_for_test();
    assert!(!super::super::remote::drain_dir(dir.path(), Some(&live_pace)));
}

#[test]
fn paced_sshfs_call_sets_sshfs_flag_and_coalesces_rapid_beats() {
    let dir = TestDir::new("paced-sshfs-flag");
    let root = dir.path().to_path_buf();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
        root.display()
    );
    let _body = iomount::test_hold_body(body);
    let table = iomount::mount_table().unwrap();
    let (is_sshfs, limit_ms) = iomount::call_paced_in(
        &root,
        &table,
        "sort",
        Duration::from_millis(500),
        |pace| {
            for _ in 0..2_000 {
                pace.beat();
            }
            (pace.is_sshfs(), pace.limit_ms())
        },
    )
    .expect("rapid coalesced beats must succeed cleanly");
    assert!(is_sshfs);
    assert!((limit_ms - 500.0).abs() < 1.0);
}
