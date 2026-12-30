use super::{
    assert_thumbnail_retired, assert_thumbnail_retired_after, hold_row_thumbnail, hold_thumbnail,
    inject_overflow, refill_rows, refill_window, R2NoopHarness, TestDir,
};
use crate::backend::{
    fifotest, run::extend_search_listing, searchrowcache::ROW_CAP, searchwatch::RowTouch, statx,
    windowreq,
};
use std::{fs, path::Path, process::Command};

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

    assert_eq!(fs::read(&needle).unwrap(), b"old");
    dir.isolated_write("other", "new");
    assert_eq!(fs::read(&needle).unwrap(), b"new");
    let fresh = statx::entry(&needle).unwrap();
    assert_eq!(shown[0].ino, Some(fresh.ino));
    assert_eq!(shown[0].dev, fresh.dev);
    assert_eq!(shown[0].size, fresh.size);
    assert_eq!(shown[0].mode, fresh.mode);
    assert_eq!(shown[0].birth, fresh.birth);

    // Pin the publication snapshot to an exact timestamp tie without consuming inode events.
    shown[0].mtime = fresh.mtime.0;
    shown[0].watch.as_mut().unwrap().ctime = fresh.ctime;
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

#[test]
fn equal_facts_hard_link_rewrite_retires_thumbnail_without_refill() {
    assert_equal_facts_hard_link_rewrite_retires_thumbnail(false);
}

#[test]
fn equal_facts_hard_link_rewrite_retires_thumbnail_after_refill() {
    assert_equal_facts_hard_link_rewrite_retires_thumbnail(true);
}

fn assert_single_link_window_ignores_unrelated_close(total: usize, start: usize, count: usize) {
    let dir = TestDir::new("single-link-scroll");
    dir.isolated_file("noise", "old");
    let status = Command::new("sh")
        .args(["-c", r#"for path do printf v > "$path" || exit; done"#, "sh"])
        .args((0..total).map(|row| format!("needle_{row:03}.txt")))
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success(), "fixture writer exited with {status}");
    let mut h = R2NoopHarness::open(&dir, "needle_", count, false);
    assert_eq!(h.st.listing.len(), count);
    if start != 0 {
        assert!(extend_search_listing(&mut h.st, total));
        assert_eq!(h.st.listing.len(), total);
    }
    let shown = refill_rows(&mut h, start, count);
    assert!(shown.contains(&format!(r#""n":"needle_{start:03}.txt""#)));
    assert!(shown.contains(&format!(r#""n":"needle_{:03}.txt""#, start + count - 1)));
    assert_eq!(h.st.window_meta.len(), count);

    dir.isolated_write("noise", "new");
    h.watch_core().wait_touched(Path::new("noise"));
    let misses = |h: &R2NoopHarness| h.st.search_session.as_ref().unwrap().row_cache.misses;
    let before = misses(&h);
    let wire = h.drain_worker_delta();
    let head_stats = misses(&h) - before;
    let listed = wire.matches(r#""t":"listed""#).count();
    assert_eq!((h.st.generation, listed, head_stats), (1, 0, 0));
    assert!(wire.is_empty(), "{wire}");
    h.close();
}

#[test]
fn deep_scroll_single_link_rows_ignore_unrelated_close_without_head_stats() {
    assert_single_link_window_ignores_unrelated_close(2 * ROW_CAP, ROW_CAP, ROW_CAP);
}

#[test]
fn single_link_window_one_past_history_cap_ignores_unrelated_close() {
    let count = ROW_CAP + 1;
    assert_single_link_window_ignores_unrelated_close(count, 0, count);
}
