use super::{
    assert_thumbnail_retired, assert_thumbnail_retired_after, finish_thumbnail, hold_row_thumbnail, hold_thumbnail,
    inject_overflow, refill_rows, refill_window, R2NoopHarness, TestDir,
};
use crate::backend::{
    fifotest, meta, run::extend_search_listing, searchrowcache::ROW_CAP, searchwatch::RowTouch, statx,
    windowreq,
};
use std::{fs, os::unix::fs::MetadataExt, path::Path, process::Command};

#[test]
fn hard_link_truncation_retires_thumbnail_after_window_shift() {
    let dir = TestDir::new("hard-link-window-shift");
    let needle = dir.isolated_file("needle.jpg", "old");
    dir.isolated_file("needle_z.jpg", "tail");
    fs::hard_link(&needle, dir.join("other")).unwrap();
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let job = hold_thumbnail(&mut h, &dir, &needle);
    assert!(extend_search_listing(&mut h.st, 2));

    dir.isolated_write("other", "");
    assert!(refill_window(&mut h).contains(r#""s":0"#));
    assert!(refill_rows(&mut h, 1, 1).contains(r#""n":"needle_z.jpg""#));
    h.watch_core().wait_touched(Path::new("other"));

    let wire = h.drain_worker_delta();
    assert!(refill_window(&mut h).contains(r#""n":"needle.jpg""#));
    assert_thumbnail_retired_after(h, &dir, job, &wire);
}

fn assert_tail_fifo_retires_thumbnail_after_shift(overflow: bool) {
    let dir = TestDir::new("tail-fifo-window-shift");
    dir.isolated_file("needle.jpg", "");
    let tail = dir.isolated_file("needle_z.jpg", "old");
    let stage = dir.join(".stage");
    fifotest::mkfifo(&stage);
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    assert!(extend_search_listing(&mut h.st, 2));
    assert!(refill_rows(&mut h, 1, 1).contains(r#""n":"needle_z.jpg""#));
    let job = hold_row_thumbnail(&mut h, &dir, &tail, 1);

    fs::rename(stage, &tail).unwrap();
    let fifo = refill_rows(&mut h, 1, 1);
    let mode = crate::json::field_usize(fifo, "p").unwrap() as u32;
    assert_eq!(mode & libc::S_IFMT, libc::S_IFIFO, "{fifo}");
    assert!(refill_window(&mut h).contains(r#""n":"needle.jpg""#));
    let destination = Path::new("needle_z.jpg");
    h.watch_core().wait_touched(destination);
    if overflow {
        let discarded = h.watch_core().drain();
        assert!(discarded.row_touches.get(destination) == Some(&RowTouch::Destination));
        while h.rx.try_recv().is_ok() {}
        inject_overflow(&h);
    }

    let wire = h.drain_worker_delta();
    if h.st.listing.len() < 2 {
        assert!(extend_search_listing(&mut h.st, 2));
    }
    assert!(refill_rows(&mut h, 1, 1).contains(r#""n":"needle_z.jpg""#));
    assert_thumbnail_retired_after(h, &dir, job, &wire);
}

#[test]
fn delivered_tail_fifo_retires_thumbnail_after_window_shift() {
    assert_tail_fifo_retires_thumbnail_after_shift(false);
}

#[test]
fn overflow_tail_fifo_retires_thumbnail_after_window_shift() {
    assert_tail_fifo_retires_thumbnail_after_shift(true);
}

fn assert_equal_facts_hard_link_rewrite_retires_thumbnail(refill: bool) {
    let dir = TestDir::new("hard-link-equal-facts");
    let needle = dir.isolated_file("needle.jpg", "old");
    fs::hard_link(&needle, dir.join("other")).unwrap();
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let job = hold_thumbnail(&mut h, &dir, &needle);
    let generation = h.st.generation;
    let (mut shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.has_unchanged_inode(generation, &needle, &shown[0]));
    assert_eq!(shown[0].watch.unwrap().links, 2);

    rewrite_with_tied_facts(&dir, &needle, &mut shown[0]);
    h.st.search_remap.window = Default::default();
    h.st.search_remap.window.record(generation, 0, &shown);
    if refill {
        assert!(refill_window(&mut h).contains(r#""s":3"#));
        let cache = &h.st.search_session.as_ref().unwrap().row_cache;
        assert!(!cache.has_unchanged_inode(generation, &needle, &shown[0]));
    }

    h.watch_core().wait_touched(Path::new("other"));
    assert_thumbnail_retired(h, &dir, job);
}

fn rewrite_with_tied_facts(
    dir: &TestDir, needle: &Path,
    shown: &mut crate::backend::meta::Meta,
) {
    assert_eq!(fs::read(needle).unwrap(), b"old");
    dir.isolated_write("other", "new");
    assert_eq!(fs::read(needle).unwrap(), b"new");
    let fresh = statx::entry(needle).unwrap();
    assert_eq!(shown.ino, Some(fresh.ino));
    assert_eq!(shown.dev, fresh.dev);
    assert_eq!(shown.size, fresh.size);
    assert_eq!(shown.mode, fresh.mode);
    assert_eq!(shown.birth, fresh.birth);

    // Pin the publication snapshot to an exact timestamp tie without consuming inode events.
    shown.mtime = fresh.mtime.0;
    shown.watch.as_mut().unwrap().ctime = fresh.ctime;
}

#[test]
fn equal_facts_hard_link_rewrite_retires_thumbnail_without_refill() {
    assert_equal_facts_hard_link_rewrite_retires_thumbnail(false);
}

#[test]
fn equal_facts_hard_link_rewrite_retires_thumbnail_after_refill() {
    assert_equal_facts_hard_link_rewrite_retires_thumbnail(true);
}

fn write_matches(dir: &TestDir, total: usize, ext: &str, directory: Option<usize>) {
    if let Some(row) = directory {
        let path = dir.dir(&format!("needle_{row:03}.{ext}"));
        assert!(fs::metadata(path).unwrap().nlink() >= 2);
    }
    let status = Command::new("sh")
        .args(["-c", r#"for path do printf v > "$path" || exit; done"#, "sh"])
        .args((0..total).filter(|row| Some(*row) != directory).map(|row| format!("needle_{row:03}.{ext}")))
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success(), "fixture writer exited with {status}");
}

fn assert_single_link_window_ignores_unrelated_close(total: usize, start: usize, count: usize, mixed: bool) {
    let dir = TestDir::new("single-link-scroll");
    dir.isolated_file("noise", "old");
    write_matches(&dir, total, "txt", mixed.then_some(1));
    let mut h = R2NoopHarness::open(&dir, "needle_", count, false);
    assert_eq!(h.st.listing.len(), count);
    if start != 0 {
        assert!(extend_search_listing(&mut h.st, total));
        assert_eq!(h.st.listing.len(), total);
    }
    if mixed {
        assert!((0..ROW_CAP).any(|row| h.st.listing.is_dir(row)
            && h.st.listing.name(row) == "needle_001.txt"));
    }
    let first = h.st.listing.name(start).to_owned();
    let last = h.st.listing.name(start + count - 1).to_owned();
    let shown = refill_rows(&mut h, start, count);
    assert!(shown.contains(&format!(r#""n":"{first}""#)));
    assert!(shown.contains(&format!(r#""n":"{last}""#)));
    assert_eq!(h.st.window_meta.len(), count);

    dir.isolated_write("noise", "new");
    h.watch_core().wait_touched(Path::new("noise"));
    let misses = |h: &R2NoopHarness| h.st.search_session.as_ref().unwrap().row_cache.misses;
    let names: Vec<_> = (0..h.st.listing.len()).map(|row| h.st.listing.name(row).to_owned()).collect();
    let before = misses(&h);
    let calls = statx::calls::watch(dir.path());
    let wire = h.drain_worker_delta();
    let head_misses = misses(&h) - before;
    let listed = wire.matches(r#""t":"listed""#).count();
    let listed_stats: usize = names.iter().map(|name| calls.for_name(name).len()).sum();
    assert_eq!((h.st.generation, listed, head_misses), (1, 0, 0), "{listed_stats} listed path statx calls");
    assert_eq!(listed_stats, 0, "statx probed listed paths during an unrelated close");
    assert!(wire.is_empty(), "{wire}");
    h.close();
}

#[test]
fn deep_scroll_single_link_rows_ignore_unrelated_close_without_head_stats() {
    assert_single_link_window_ignores_unrelated_close(2 * ROW_CAP, ROW_CAP, ROW_CAP, false);
}

#[test]
fn single_link_window_one_past_history_cap_ignores_unrelated_close() {
    let count = ROW_CAP + 1;
    assert_single_link_window_ignores_unrelated_close(count, 0, count, false);
}

#[test]
fn deep_scroll_with_directory_ignores_unrelated_close_without_head_stats() {
    assert_single_link_window_ignores_unrelated_close(2 * ROW_CAP, ROW_CAP, ROW_CAP, true);
}

#[test]
fn window_with_directory_one_past_history_cap_ignores_unrelated_close() {
    let count = ROW_CAP + 1;
    assert_single_link_window_ignores_unrelated_close(count, 0, count, true);
}

fn assert_tail_close(refill: bool, unrelated: bool) {
    let dir = TestDir::new("pending-tail-close");
    dir.isolated_file("noise", "old");
    write_matches(&dir, 2 * ROW_CAP, "jpg", None);
    let mut h = R2NoopHarness::open(&dir, "needle_", ROW_CAP, false);
    assert_eq!(h.st.listing.len(), ROW_CAP);
    assert!(extend_search_listing(&mut h.st, 2 * ROW_CAP));
    let tail = 2 * ROW_CAP - 1;
    let name = "needle_699.jpg";
    let path = dir.join(name);
    assert_eq!(h.st.listing.name(tail), name);
    assert!(refill_rows(&mut h, ROW_CAP, ROW_CAP).contains(name));
    let job = hold_row_thumbnail(&mut h, &dir, &path, tail);
    assert!(!refill_rows(&mut h, ROW_CAP - 1, ROW_CAP).contains(name));

    let (touched, contents) = if unrelated { ("noise", "new") } else { (name, "") };
    dir.isolated_write(touched, contents);
    if refill {
        let wire = refill_rows(&mut h, ROW_CAP, ROW_CAP);
        let row = &wire[wire.find(&format!(r#""n":"{name}""#)).expect("refilled tail row")..];
        assert_eq!(crate::json::field_usize(row, "s"), Some(0), "{row}");
        assert!(!refill_rows(&mut h, ROW_CAP - 1, ROW_CAP).contains(name));
    }
    h.watch_core().wait_touched(Path::new(touched));
    let wire = h.drain_worker_delta();
    if h.st.listing.len() <= tail {
        assert!(extend_search_listing(&mut h.st, tail + 1));
    }
    assert!(refill_rows(&mut h, tail, 1).contains(name));
    if unrelated {
        assert_eq!(h.st.generation, 1, "{wire}");
        assert!(wire.is_empty(), "{wire}");
        let completion = String::from_utf8(finish_thumbnail(&mut h, &dir, job)).unwrap();
        assert_eq!(completion.matches(r#""t":"thumbed""#).count(), 2, "{completion}");
        assert!(completion.contains(r#""thumbListing":1}"#), "{completion}");
        h.close();
    } else {
        assert_thumbnail_retired_after(h, &dir, job, &wire);
    }
}

#[test]
fn direct_tail_close_retires_pending_thumbnail_after_shift() {
    assert_tail_close(false, false);
}

#[test]
fn direct_tail_close_retires_pending_thumbnail_after_refills_and_shift() {
    assert_tail_close(true, false);
}

#[test]
fn unrelated_close_keeps_off_window_single_link_thumbnail_quiet() {
    assert_tail_close(false, true);
}

fn assert_shifted_alias_refreshes(row: usize, refill: bool, shift_first: bool, hold: bool) {
    let dir = TestDir::new("pending-alias-window-shift");
    let (name, next) = if row == 0 {
        ("needle.jpg".to_owned(), "needle_z.jpg".to_owned())
    } else {
        write_matches(&dir, row, "jpg", None);
        (format!("needle_{row:03}.jpg"), format!("needle_{:03}.jpg", row + 1))
    };
    let needle = dir.isolated_file(&name, "old");
    dir.isolated_file(&next, "next");
    fs::hard_link(&needle, dir.join("other")).unwrap();
    let head = if row == 0 { 1 } else { ROW_CAP };
    let mut h = R2NoopHarness::open(&dir, "needle", head, false);
    // Capture the head without arming its cache, which would keep the small tail window cold.
    let head_metas = (row != 0).then(|| meta::stat_range(&h.st.base, &h.st.listing, 0, head).0);
    assert!(extend_search_listing(&mut h.st, row + 2));
    let shift = if row == 0 { 1 } else { row - 1 };
    let next = h.st.listing.name(shift).to_owned();
    assert_eq!(h.st.listing.name(row), name);
    assert!(refill_rows(&mut h, row, 1).contains(&name));
    assert!(refill_rows(&mut h, row, 1).contains(&name));
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.rendered(&needle).is_some(), "the alias row must be armed before the write");
    let job = hold.then(|| hold_row_thumbnail(&mut h, &dir, &needle, row));
    let (mut shown, _) = windowreq::window_metas(&mut h.st, row, 1).unwrap();
    assert_eq!(shown[0].watch.unwrap().links, 2);

    if shift_first {
        assert!(refill_rows(&mut h, shift, 1).contains(&next));
        dir.isolated_write("other", "");
    } else {
        rewrite_with_tied_facts(&dir, &needle, &mut shown[0]);
        h.st.search_remap.window = Default::default();
        if let Some(head_metas) = head_metas {
            h.st.search_remap.window.record(1, 0, &head_metas);
        }
        h.st.search_remap.window.record(1, row, &shown);
        if refill {
            assert!(refill_rows(&mut h, row, 1).contains(r#""s":3"#));
        }
        assert!(refill_rows(&mut h, shift, 1).contains(&next));
    }
    h.watch_core().wait_touched(Path::new("other"));
    let wire = h.drain_worker_delta();
    if h.st.listing.len() <= row {
        assert!(extend_search_listing(&mut h.st, row + 1));
    }
    assert!(refill_rows(&mut h, row, 1).contains(&name));
    if let Some(job) = job {
        assert_thumbnail_retired_after(h, &dir, job, &wire);
    } else {
        assert_eq!(h.st.generation, 2, "{wire}");
        assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");
        h.close();
    }
}

#[test]
fn equal_facts_hard_link_rewrite_then_shift_retires_thumbnail() {
    assert_shifted_alias_refreshes(0, false, false, true);
}

#[test]
fn equal_facts_hard_link_rewrite_then_refill_and_shift_retires_thumbnail() {
    assert_shifted_alias_refreshes(0, true, false, true);
}

#[test]
fn shift_then_hard_link_truncation_retires_thumbnail() {
    assert_shifted_alias_refreshes(0, false, true, true);
}

#[test]
fn equal_facts_tail_hard_link_rewrite_then_shift_retires_thumbnail() {
    assert_shifted_alias_refreshes(ROW_CAP, false, false, true);
}

#[test]
fn equal_facts_tail_hard_link_rewrite_then_refill_and_shift_retires_thumbnail() {
    assert_shifted_alias_refreshes(ROW_CAP, true, false, true);
}

#[test]
fn equal_facts_tail_hard_link_rewrite_then_refill_and_shift_preserves_inode_evidence() {
    assert_shifted_alias_refreshes(ROW_CAP, true, false, false);
}

#[path = "searchdelta_creation_tests.rs"]
mod creation;
