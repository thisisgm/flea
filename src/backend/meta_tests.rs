use super::*;
use crate::backend::listing::Listing;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;

#[test]
fn the_threaded_stat_returns_the_serial_rows_in_order() {
    let d = TestDir::new("statparallel");
    let mut l = Listing::new();
    for n in 0..57 {
        let name = format!("f{:02}", n);
        std::fs::write(d.join(&name), vec![b'x'; n]).expect("fixture");
        l.push(&name, false);
    }
    let (serial, _) = stat_range_at(d.path(), &l, 3, 50, f64::INFINITY);
    let (threaded, _) = stat_range_at(d.path(), &l, 3, 50, 0.0);
    assert_eq!(serial.len(), 50);
    let sizes = |m: &[Meta]| {
        m.iter()
            .map(|x| (x.size, x.mode, x.mtime))
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(&threaded), sizes(&serial));
    assert_eq!(threaded[0].size, 3, "row 3 first, in listing order");
    assert_eq!(threaded[49].size, 52);
}

fn fixture(tag: &str) -> (TestDir, Listing) {
    let d = TestDir::new(tag);
    d.file("three.txt", "abc");
    d.file("empty.txt", "");
    let mut l = Listing::new();
    l.push("three.txt", false);
    l.push("empty.txt", false);
    (d, l)
}

#[test]
fn returns_size_for_each_row_in_the_range() {
    let (d, l) = fixture("range");
    let (metas, _) = stat_range(d.path(), &l, 0, 2);
    assert_eq!(metas.len(), 2);
    assert_eq!(metas[0].size, 3);
    assert_eq!(metas[1].size, 0);
    assert!(metas[0].mtime > 0);
}

#[test]
fn a_range_past_the_end_is_clamped_not_a_panic() {
    let (d, l) = fixture("clamp");
    let (metas, _) = stat_range(d.path(), &l, 1, 500);
    assert_eq!(metas.len(), 1);
    let (metas, _) = stat_range(d.path(), &l, 99, 10);
    assert!(metas.is_empty());
}

#[test]
fn only_a_regular_file_or_a_symlink_is_offered_as_thumbnailable() {
    let (d, l) = fixture("mode");
    let (metas, _) = stat_range(d.path(), &l, 0, 1);
    assert!(
        thumbnailable(metas[0].mode),
        "a regular file must be offered"
    );
    assert!(
        thumbnailable(0o120777),
        "a symlink is stat'd when it is asked for"
    );
    assert!(
        !thumbnailable(0o010644),
        "a fifo blocks a decoder for its whole timeout"
    );
    assert!(!thumbnailable(0o140644), "a socket is not a file to decode");
    assert!(
        !thumbnailable(0o020644),
        "a character device is not a file to decode"
    );
    assert!(!thumbnailable(0o040755), "a directory has no thumbnail");
    assert!(!thumbnailable(0), "a row that vanished reports mode 0");
}

#[test]
fn a_row_that_vanished_reports_zeroes_instead_of_failing() {
    let (d, mut l) = fixture("vanished");
    l.push("never-existed.txt", false);
    let (metas, _) = stat_range(d.path(), &l, 0, 3);
    assert_eq!(metas.len(), 3);
    assert_eq!(metas[2].size, 0);
    assert_eq!(metas[2].mode, 0);
    // The claim mode 0 rests on: a row that was stat'd can never answer 0, so the two never blur.
    assert_ne!(
        metas[0].mode, 0,
        "a real row always carries its file-type bits"
    );
    assert_ne!(
        metas[1].mode, 0,
        "including the empty file, whose size really is 0"
    );
}

#[test]
fn only_a_symlink_whose_target_is_a_directory_reports_target_is_dir() {
    let d = TestDir::new("linktarget");
    d.dir("realdir");
    d.file("real.txt", "abc");
    symlink(d.join("realdir"), d.join("linkdir")).unwrap();
    symlink(d.join("real.txt"), d.join("linkfile")).unwrap();
    symlink(d.join("nowhere"), d.join("brokenlink")).unwrap();
    let mut l = Listing::new();
    // Pushed in the order stat_range answers in, which is the listing's order and not a sort.
    l.push("realdir", true);
    l.push("linkdir", false);
    l.push("linkfile", false);
    l.push("brokenlink", false);
    let (metas, _) = stat_range(d.path(), &l, 0, 4);
    assert_eq!(metas.len(), 4);
    assert!(
        !metas[0].target_is_dir,
        "a real directory is not a symlink to one, so is_dir already covers it"
    );
    assert!(
        metas[1].target_is_dir,
        "a symlink to a directory is the one row that draws as a folder"
    );
    assert!(
        !metas[2].target_is_dir,
        "a symlink to a regular file is not a folder"
    );
    assert!(
        !metas[3].target_is_dir,
        "a broken symlink resolves to nothing, which is not a folder"
    );
    assert_eq!(
        metas.iter().filter(|m| m.target_is_dir).count(),
        1,
        "exactly one of the four"
    );
    assert_eq!(
        metas[0].target, "",
        "a real directory has no target and pays no readlink"
    );
    assert_eq!(
        metas[1].target,
        d.join("realdir").to_string_lossy(),
        "the link's target is the link's own bytes"
    );
    assert_eq!(metas[2].target, d.join("real.txt").to_string_lossy());
    assert_eq!(
        metas[3].target,
        d.join("nowhere").to_string_lossy(),
        "a broken link still names where it points"
    );
}

#[test]
fn the_pass_stats_every_row_once_in_listing_order() {
    let d = TestDir::new("statall");
    let mut l = Listing::new();
    // 25 rows: no core count on a desktop divides it, so the last chunk is short and every
    // boundary between two workers' chunks is exercised whatever available_parallelism says.
    for i in 0..25 {
        let name = format!("f{}", i);
        d.file(&name, &"x".repeat(i));
        l.push(&name, false);
    }
    let (stats, _) = stat_all(d.path(), &l);
    assert_eq!(stats.len(), 25);
    for (i, s) in stats.iter().enumerate() {
        assert_eq!(s.size as usize, i, "row {} was written {} bytes long", i, i);
        assert!(s.mtime > 0, "row {} carries a real mtime", i);
    }
}

#[test]
fn the_pass_lstats_so_a_dangling_link_has_a_size_and_a_vanished_row_has_zeroes() {
    let d = TestDir::new("statallgone");
    symlink("never-existed", d.join("dangling")).unwrap();
    let mut l = Listing::new();
    l.push("dangling", false);
    l.push("never-existed", false);
    let (stats, _) = stat_all(d.path(), &l);
    assert_eq!(stats.len(), 2);
    // The same lstat stat_range makes, so the order agrees with the s the column shows for the link.
    assert_eq!(
        stats[0].size as usize,
        "never-existed".len(),
        "a link's size is its target path"
    );
    assert_eq!(
        (stats[1].size, stats[1].mtime),
        (0, 0),
        "the zeroes stat_range would send"
    );
    let (none, _) = stat_all(d.path(), &Listing::new());
    assert!(
        none.is_empty(),
        "an empty listing spawns no work and answers nothing"
    );
}

#[test]
fn stat_passes_keep_exact_bytes_and_fall_back_to_paths_when_needed() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;

    let d = TestDir::new("stat-fallback");
    let folder = d.dir("folder");
    let sub = "a".repeat(200);
    let nested = format!("{sub}/{sub}/{sub}");
    d.dir(&format!("folder/{sub}"));
    d.dir(&format!("folder/{sub}/{sub}"));
    d.file(&format!("folder/{nested}"), "long path");
    let raw = b"bytes-\xff";
    std::fs::write(folder.join(std::ffi::OsStr::from_bytes(raw)), b"raw").unwrap();

    let mut l = Listing::new();
    l.push(&flea::bytename::name_text(raw), false);
    l.push(&nested, false);
    for mode in [0o700, 0o100] {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        let (rows, _) = stat_range(&folder, &l, 0, 2);
        let (stats, _) = stat_all(&folder, &l);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((rows[0].size, rows[1].size), (3, 9));
        assert_eq!((stats[0].size, stats[1].size), (3, 9));
    }
}

#[test]
fn paced_read_all_stops_early_in_serial_tail_and_parallel_paths() {
    use crate::backend::iomount::Pace;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let make_listing = |count: usize| {
        let mut l = Listing::new();
        for n in 0..count {
            l.push(&format!("f{n:03}"), false);
        }
        l
    };
    let empty = Stat { size: 0, mtime: 0 };
    let one = Stat { size: 7, mtime: 8 };
    let workers = stat_workers();

    // Small serial pass: stopping on row 0 skips the remaining rows without reading them.
    let small = make_listing(16);
    let pace = Pace::test_stoppable();
    let visited = AtomicUsize::new(0);
    let (stats, _) = with_pace(&pace, || {
        stat_all_with(&small, |i, _, _| {
            visited.fetch_add(1, Ordering::AcqRel);
            if i == 0 {
                pace.stop_for_test();
            }
            one
        })
    });
    assert_eq!(
        visited.load(Ordering::Acquire),
        1,
        "serial loop must stop after pace abandons"
    );
    assert_eq!(stats[0].size, 7);
    assert!(stats[1..].iter().all(|s| s.size == 0 && s.mtime == 0));

    // Slow serial row that stops before the threaded tail must not spawn tail workers.
    let pace = Pace::test_stoppable();
    let visited = AtomicUsize::new(0);
    let caller = std::thread::current().id();
    let other_thread = AtomicBool::new(false);
    let (stats, _) = with_pace(&pace, || {
        stat_all_with(&small, |i, _, _| {
            visited.fetch_add(1, Ordering::AcqRel);
            if std::thread::current().id() != caller {
                other_thread.store(true, Ordering::Release);
            }
            if i == 0 {
                std::thread::sleep(std::time::Duration::from_millis(25));
                pace.stop_for_test();
            }
            one
        })
    });
    assert_eq!(
        visited.load(Ordering::Acquire),
        1,
        "abandoned slow serial row must not read tail"
    );
    assert!(
        !other_thread.load(Ordering::Acquire),
        "abandoned slow serial pass must not spawn tail"
    );
    assert!(stats[1..].iter().all(|s| s.size == 0));

    // Slow serial pass that enters the threaded tail stops every tail worker at its next row.
    let tail_n = (workers * 4 + 4).clamp(16, READ_PARALLEL_ROWS - 1);
    let tail_listing = make_listing(tail_n);
    let pace = Pace::test_stoppable();
    let visited = AtomicUsize::new(0);
    let (stats, _) = with_pace(&pace, || {
        stat_all_with(&tail_listing, |i, _, _| {
            visited.fetch_add(1, Ordering::AcqRel);
            if i == 0 {
                std::thread::sleep(std::time::Duration::from_millis(25));
            } else {
                pace.stop_for_test();
            }
            one
        })
    });
    let tail_visited = visited.load(Ordering::Acquire);
    assert!(
        tail_visited <= 1 + workers && tail_visited < tail_n,
        "threaded tail must stop promptly: visited {tail_visited} of {tail_n} (workers={workers})"
    );
    assert!(stats.iter().any(|s| s.size == 0));

    // Parallel pass stops each worker at its next row, and skips all work if already stopped.
    let par_n = (workers * 4 + 4).max(16);
    let par_listing = make_listing(par_n);
    let pace = Pace::test_stoppable();
    let visited = AtomicUsize::new(0);
    let (stats, _) = with_pace(&pace, || {
        read_all(
            &par_listing,
            empty,
            |_| empty,
            |_, _, _| {
                visited.fetch_add(1, Ordering::AcqRel);
                pace.stop_for_test();
                one
            },
            true,
        )
    });
    let par_visited = visited.load(Ordering::Acquire);
    assert!(
        par_visited <= workers && par_visited < par_n,
        "parallel pass must stop promptly: visited {par_visited} of {par_n} (workers={workers})"
    );
    assert!(stats.iter().any(|s| s.size == 0));

    let visited_pre = AtomicUsize::new(0);
    let (stats_pre, _) = with_pace(&pace, || {
        read_all(
            &par_listing,
            empty,
            |_| empty,
            |_, _, _| {
                visited_pre.fetch_add(1, Ordering::AcqRel);
                one
            },
            true,
        )
    });
    assert_eq!(
        visited_pre.load(Ordering::Acquire),
        0,
        "already-stopped parallel pass reads no rows"
    );
    assert!(stats_pre.iter().all(|s| s.size == 0));
}
