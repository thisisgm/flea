//! Round 2 regression tests for B1 (symlink check cap), B2 (cache-replay read_ms), and B3 (quit ReadCap).
use super::*;
use crate::backend::iomount::{self, ReadCap};
use crate::backend::testdir::TestDir;
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn row_meta(mode: u32, size: u64) -> Meta {
    Meta {
        ino: Some(size + 1),
        birth: None,
        size,
        mtime: 100,
        mode,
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

fn row_idx(row: &WindowRow) -> u64 {
    row.name[1..4].parse().unwrap()
}

#[test]
fn b1_symlink_and_vanished_windows_cap_serial_probes_and_run_parallel() {
    // 60 slow symlinks after refill: check loop must stop at cap/slow_ms and hand the rest to threads.
    let rows = plain_rows(60);
    let main_tid = std::thread::current().id();
    let serial_probes = AtomicUsize::new(0);
    let threads = Mutex::new(HashSet::new());
    let refills = Cell::new(0usize);
    let (metas, _, kept_nothing) = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &rows,
        true,
        Some(150.0),
        rows.len(),
        0.0,
        5_000.0,
        None,
        |r, _| {
            let tid = std::thread::current().id();
            threads.lock().unwrap().insert(tid);
            if tid == main_tid {
                serial_probes.fetch_add(1, Ordering::Relaxed);
            }
            (row_meta(S_IFLNK | 0o777, row_idx(r)), 40.0)
        },
        |_| {
            refills.set(refills.get() + 1);
            true
        },
    );
    assert_eq!((metas.len(), refills.get(), kept_nothing), (60, 1, false));
    // Row 0 + at most REFILL_CHECK_ROWS + 1 initial serial row in stat_pass_paced before spawning threads.
    assert!(
        serial_probes.load(Ordering::Relaxed) <= 1 + REFILL_CHECK_ROWS + 1,
        "symlink window stayed serial: {} main-thread probes",
        serial_probes.load(Ordering::Relaxed)
    );
    assert!(
        threads.into_inner().unwrap().len() > 1,
        "symlink window must hand remaining rows to parallel stat_pass_paced"
    );

    // 60 fast vanished (mode 0) rows after refill with real SLOW_PASS_MS still cap serial check probes.
    let vanished_serial = AtomicUsize::new(0);
    let vanished_threads = Mutex::new(HashSet::new());
    let (v_metas, _, v_failed) = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &rows,
        true,
        Some(150.0),
        rows.len(),
        0.0,
        5_000.0,
        None,
        |r, _| {
            let tid = std::thread::current().id();
            vanished_threads.lock().unwrap().insert(tid);
            if tid == main_tid {
                vanished_serial.fetch_add(1, Ordering::Relaxed);
            }
            let ms = if row_idx(r) == 0 { 40.0 } else { 0.05 };
            (row_meta(0, row_idx(r)), ms)
        },
        |_| true,
    );
    assert_eq!((v_metas.len(), v_failed), (60, false));
    assert!(
        vanished_serial.load(Ordering::Relaxed) <= 1 + REFILL_CHECK_ROWS + 1,
        "vanished window stayed serial: {} main-thread probes",
        vanished_serial.load(Ordering::Relaxed)
    );
    assert!(
        vanished_threads.into_inner().unwrap().len() > 1,
        "vanished window must hand remaining rows to parallel stat_pass_paced"
    );

    // One vanished row followed by a slow regular row within cap still detects cache=no.
    let (_, _, detected_cache_no) = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &plain_rows(10),
        false,
        Some(150.0),
        10,
        SLOW_PASS_MS,
        5_000.0,
        None,
        |r, _| {
            let i = row_idx(r);
            if i == 1 {
                (row_meta(0, i), 0.05)
            } else {
                (row_meta(S_IFREG | 0o644, i), 40.0)
            }
        },
        |_| true,
    );
    assert!(detected_cache_no, "live row after one vanished row still marks cache=no");
}

#[test]
fn b2_cache_replay_read_ms_is_treated_as_unknown_and_skips_refill() {
    let rows = plain_rows(60);
    // Tiny cache-replay read_ms (0.2 ms or <= first_ms) and large-folder local FUSE replay (150 ms for 100k).
    for (folder_rows, first_ms, read_ms, why) in [
        (60, 40.0, 0.2, "sub-millisecond sshfs cache_readdir replay"),
        (60, 40.0, 2.5, "below SLOW_ROW_MS replay"),
        (60, 40.0, 40.0, "read_ms equal to single stat first_ms"),
        (60, 40.0, 55.0, "read_ms not clearly above first_ms"),
        (100_000, 150.0, 150.0, "100k folder cached FUSE replay at 150 ms RTT"),
        (100_000, 40.0, 150.0, "100k folder cached FUSE replay at 40 ms RTT"),
        (50_000, 100.0, 200.0, "50k folder cached FUSE replay at 100 ms RTT"),
    ] {
        let refills = Cell::new(0usize);
        let (out, _, failed) = stat_window_rows_sshfs_with(
            Path::new("/mnt/ssh"),
            &rows,
            false,
            Some(read_ms),
            folder_rows,
            SLOW_PASS_MS,
            5_000.0,
            None,
            |r, _| (row_meta(S_IFREG | 0o644, row_idx(r)), first_ms),
            |_| {
                refills.set(refills.get() + 1);
                true
            },
        );
        assert_eq!((refills.get(), failed, out.len()), (0, false, 60), "{why}");
    }

    // Sort path rejects cached replay for a large listing too (even when Listing has fewer visible rows via read_rows).
    let mut big = Listing::new();
    big.read_ms = Some(150.0);
    big.read_rows = 100_000;
    for i in 0..40 {
        big.push(&format!("f{i:03}.txt"), false);
    }
    let sort_refills = AtomicUsize::new(0);
    let (stats, _) = super::super::remote::read_all_sshfs_with(
        Path::new("/mnt/ssh"),
        &big,
        Stat { size: 0, mtime: 0 },
        big.read_ms,
        15_000.0,
        None,
        |i, _, _| (Stat { size: i as u64, mtime: 1 }, 40.0),
        |_| {
            sort_refills.fetch_add(1, Ordering::Relaxed);
            true
        },
    );
    assert_eq!((sort_refills.load(Ordering::Relaxed), stats.len()), (0, 40));

    // Real uncached slow remote read (e.g. 1000 rows taking 450 ms at 40 ms RTT) still refills.
    let live_refills = Cell::new(0usize);
    let warm = AtomicBool::new(false);
    let _ = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &rows,
        false,
        Some(450.0),
        1_000,
        SLOW_PASS_MS,
        5_000.0,
        None,
        |r, _| {
            let ms = if warm.load(Ordering::Acquire) { 0.05 } else { 40.0 };
            (row_meta(S_IFREG | 0o644, row_idx(r)), ms)
        },
        |_| {
            live_refills.set(live_refills.get() + 1);
            warm.store(true, Ordering::Release);
            true
        },
    );
    assert_eq!(live_refills.get(), 1, "plausible live server read must still refill");

    // scan records total raw entries including hidden files so hidden-off listings keep the true count.
    let dir = TestDir::new("b2-scan-read-rows");
    let sub = dir.dir("sub");
    for i in 0..5 {
        std::fs::write(sub.join(format!(".hid{i}")), "h").unwrap();
    }
    std::fs::write(sub.join("vis.txt"), "v").unwrap();
    let (listed, _) = crate::backend::scan::scan(sub.to_str().unwrap(), false).unwrap();
    assert_eq!((listed.len(), listed.read_rows), (1, 6));
}

#[test]
fn b2_r2_pipelined_large_sshfs_folders_refill() {
    use super::super::remote::should_refill;

    // Default sshfs pipelines up to 32 x 100-entry READDIR requests per RTT; real large folders must refill.
    assert!(should_refill(150.0, 59, 20_000, Some(1_780.0), 5_000.0));
    assert!(should_refill(150.0, 19_999, 20_000, Some(1_780.0), 15_000.0));
    assert!(should_refill(40.0, 9_999, 10_000, Some(320.0), 15_000.0));

    // Dangerous cached replays on large folders still fail the plausibility floor.
    assert!(!should_refill(150.0, 59, 100_000, Some(150.0), 5_000.0));
    assert!(!should_refill(40.0, 59, 100_000, Some(150.0), 5_000.0));

    // Live 20,000-row folder window at 150 ms RTT refills once via drain_dir.
    let rows = plain_rows(60);
    let refills = Cell::new(0usize);
    let warm = AtomicBool::new(false);
    let _ = stat_window_rows_sshfs_with(
        Path::new("/mnt/ssh"),
        &rows,
        false,
        Some(1_780.0),
        20_000,
        SLOW_PASS_MS,
        5_000.0,
        None,
        |r, _| {
            let ms = if warm.load(Ordering::Acquire) { 0.05 } else { 150.0 };
            (row_meta(S_IFREG | 0o644, row_idx(r)), ms)
        },
        |_| {
            refills.set(refills.get() + 1);
            warm.store(true, Ordering::Release);
            true
        },
    );
    assert_eq!(refills.get(), 1, "20k pipelined sshfs folder must refill");
}

#[test]
fn b3_read_cap_bounds_beating_paced_call_without_marking_mount_stuck() {
    let dir = TestDir::new("b3-paced-cap");
    let root = dir.path().to_path_buf();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw
2 1 0:2 / {} rw - nfs4 srv:/export rw
",
        root.display()
    );
    let _body = iomount::test_hold_body(body);
    let table = iomount::mount_table().unwrap();

    // Unarmed cap: beating read runs past 2x silence cleanly.
    let unarmed = Arc::new(ReadCap::default());
    let ok = iomount::call_paced_capped_in(
        &root,
        &table,
        "sort",
        Duration::from_millis(80),
        Some(unarmed),
        |pace| {
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(25));
                pace.beat();
            }
            42usize
        },
    );
    assert_eq!(ok.unwrap(), 42);

    // Armed mid-flight: stops at total_limit instead of beating forever, does NOT mark mount stuck.
    let cap = Arc::new(ReadCap::default());
    let arm_cap = Arc::clone(&cap);
    let stopped_seen = Arc::new(AtomicBool::new(false));
    let worker_stopped = Arc::clone(&stopped_seen);
    let armer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        arm_cap.arm();
    });
    let began = Instant::now();
    let err = iomount::call_paced_capped_in(
        &root,
        &table,
        "sort",
        Duration::from_millis(120),
        Some(cap),
        move |pace| {
            for _ in 0..100 {
                if pace.stopped() {
                    worker_stopped.store(true, Ordering::Release);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
                pace.beat();
            }
        },
    )
    .expect_err("armed ReadCap must stop a continuously beating read");
    let _ = armer.join();
    assert!(began.elapsed() < Duration::from_secs(1), "capped read took {:?}", began.elapsed());
    assert!(err.msg.contains("is not responding"), "unexpected error: {}", err.msg);
    assert!(
        !iomount::is_stuck(&root, iomount::STUCK_TTL),
        "stopping a beating healthy read for quit must not mark its mount stuck"
    );
    let wait_stop = Instant::now();
    while !stopped_seen.load(Ordering::Acquire) && wait_stop.elapsed() < Duration::from_millis(200) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(stopped_seen.load(Ordering::Acquire), "worker must observe pace.stopped() after ReadCap");

    // Worker panic with ReadCap still disconnects as internal_failure without waiting for timeout.
    let panic_cap = Arc::new(ReadCap::default());
    let panic_begin = Instant::now();
    let panic_err = iomount::call_paced_capped_in::<()>(
        &root,
        &table,
        "sort",
        Duration::from_secs(5),
        Some(panic_cap),
        |_pace| panic!("worker crash"),
    )
    .expect_err("panicking worker must report internal_failure");
    assert!(panic_begin.elapsed() < Duration::from_secs(1));
    assert_eq!(panic_err.msg, "the operation stopped without answering.");
    assert!(!iomount::is_stuck(&root, iomount::STUCK_TTL));
}

#[test]
fn b3_read_cap_armed_before_watch_bounds_beating_read() {
    let dir = TestDir::new("b3-paced-cap-prearmed");
    let root = dir.path().to_path_buf();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw
2 1 0:2 / {} rw - nfs4 srv:/export rw
",
        root.display()
    );
    let _body = iomount::test_hold_body(body);
    let table = iomount::mount_table().unwrap();

    let cap = Arc::new(ReadCap::default());
    cap.arm();
    let stopped_seen = Arc::new(AtomicBool::new(false));
    let worker_stopped = Arc::clone(&stopped_seen);
    let began = Instant::now();
    let err = iomount::call_paced_capped_in(
        &root,
        &table,
        "sort",
        Duration::from_millis(100),
        Some(cap),
        move |pace| {
            for _ in 0..100 {
                if pace.stopped() {
                    worker_stopped.store(true, Ordering::Release);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
                pace.beat();
            }
        },
    )
    .expect_err("pre-armed ReadCap must still cap a beating read");
    assert!(began.elapsed() < Duration::from_secs(1), "pre-armed read took {:?}", began.elapsed());
    assert!(err.msg.contains("is not responding"), "unexpected error: {}", err.msg);
    assert!(!iomount::is_stuck(&root, iomount::STUCK_TTL));
    let wait_stop = Instant::now();
    while !stopped_seen.load(Ordering::Acquire) && wait_stop.elapsed() < Duration::from_millis(200) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(stopped_seen.load(Ordering::Acquire), "worker must observe pace.stopped() after pre-armed ReadCap");
}
