use super::{R2NoopHarness, TestDir};
use crate::backend::{searchwatch::OVERFLOW, statx, windowreq};
use std::fs;
use std::path::Path;

fn inject_overflow(h: &R2NoopHarness) {
    let mut event = [0; 16];
    event[..4].copy_from_slice(&(-1i32).to_ne_bytes());
    event[4..8].copy_from_slice(&OVERFLOW.to_ne_bytes());
    h.watch_core().ingest(&event);
}

fn assert_overflow_keeps_rewrite(surviving_close: bool, refill: bool) {
    for (before, after) in [("old", "new"), ("", "")] {
        let dir = TestDir::new("overflow-stage");
        let needle = dir.isolated_file("needle.txt", before);
        dir.dir("deep");
        dir.isolated_file("deep/noise", "");
        let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
        let generation = h.st.generation;
        let (mut shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
        let stage = dir.join(".stage");
        fs::rename(&needle, &stage).unwrap();
        if before != after {
            dir.isolated_write(".stage", after);
        }
        fs::rename(stage, &needle).unwrap();
        assert_eq!(fs::read(&needle).unwrap(), after.as_bytes());

        // Model equal timestamps without re-reading the row through its independent cache.
        let fresh = statx::entry(&needle).unwrap();
        assert_eq!(shown[0].ino, Some(fresh.ino));
        assert_eq!(shown[0].size, fresh.size);
        shown[0].mtime = fresh.mtime.0;
        shown[0].watch.as_mut().unwrap().ctime = fresh.ctime;
        h.st.search_remap.window.record(generation, 0, &shown);
        h.watch_core().flush();
        h.watch_core().drain();
        while h.rx.try_recv().is_ok() {}

        if refill {
            refill_window(&mut h);
        }

        if surviving_close {
            dir.isolated_write("deep/noise", "unrelated");
            h.watch_core().wait_touched(Path::new("deep/noise"));
        }
        inject_overflow(&h);
        let wire = h.drain_worker_delta();
        let refresh = usize::from(before != after);
        assert_eq!(h.st.generation, generation + refresh as u64, "{before:?}: {wire}");
        assert_eq!(wire.matches(r#""t":"listed""#).count(), refresh, "{wire}");
        if refresh == 0 {
            assert_eq!(wire.lines().count(), 1, "{wire}");
            assert!(wire.contains(r#""t":"searchcoverage""#), "{wire}");
        }
        assert!(h.drain_worker_delta().is_empty());
        h.close();
    }
}

#[test]
fn bare_kernel_overflow_recovers_hidden_staging_rewrite() {
    assert_overflow_keeps_rewrite(false, false);
}

#[test]
fn kernel_overflow_with_surviving_close_recovers_hidden_staging_rewrite() {
    assert_overflow_keeps_rewrite(true, false);
}

fn refill_window(h: &mut R2NoopHarness) {
    let generation = h.st.generation;
    h.out.clear();
    windowreq::write_window(&mut h.out, &mut h.st, 0, 1, &h.tb);
    let wire = std::str::from_utf8(&h.out).unwrap();
    assert_eq!(h.st.generation, generation, "{wire}");
    assert_eq!(wire.lines().count(), 1, "{wire}");
    assert!(wire.contains(r#""t":"rows""#), "{wire}");
}

#[test]
fn bare_kernel_overflow_after_refill_recovers_hidden_staging_rewrite() {
    assert_overflow_keeps_rewrite(false, true);
}

#[test]
fn kernel_overflow_with_surviving_close_after_refill_recovers_hidden_staging_rewrite() {
    assert_overflow_keeps_rewrite(true, true);
}

#[test]
fn kernel_overflow_refreshes_when_cleared_inode_coverage_was_refilled() {
    let dir = TestDir::new("overflow-clear-refill");
    dir.isolated_file("needle.txt", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let generation = h.st.generation;
    h.st.search_session.as_mut().unwrap().row_cache.clear();
    refill_window(&mut h);

    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 1, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");

    // The new publication can establish coverage again even though the old one lost it.
    refill_window(&mut h);
    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 1, "{wire}");
    assert!(wire.is_empty(), "{wire}");
    h.close();
}

#[test]
fn kernel_overflow_refreshes_when_inode_coverage_was_cleared() {
    let dir = TestDir::new("overflow-unarmed");
    dir.isolated_file("needle.txt", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    h.st.search_session.as_mut().unwrap().row_cache.clear();

    let generation = h.st.generation;
    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 1, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");

    // A second gap still needs proof even after the coverage status was reported.
    h.st.search_session.as_mut().unwrap().row_cache.clear();
    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 2, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");
    h.close();
}
