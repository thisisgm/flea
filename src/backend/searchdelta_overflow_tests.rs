use super::{R2NoopHarness, TestDir};
use crate::backend::{searchwatch::OVERFLOW, statx, thumbcache::Cache, thumbreq, thumbs, thumbspec::Thumbnailers, windowreq};
use std::fs;
use std::path::Path;
use std::sync::Arc;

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

fn refill_window(h: &mut R2NoopHarness) -> &str {
    let generation = h.st.generation;
    h.out.clear();
    windowreq::write_window(&mut h.out, &mut h.st, 0, 1, &h.tb);
    let wire = std::str::from_utf8(&h.out).unwrap();
    assert_eq!(h.st.generation, generation, "{wire}");
    assert_eq!(wire.lines().count(), 1, "{wire}");
    assert!(wire.contains(r#""t":"rows""#), "{wire}");
    wire
}

fn stage_empty(dir: &TestDir, needle: &Path) {
    let stage = dir.join(".stage");
    fs::rename(needle, &stage).unwrap();
    dir.isolated_write(".stage", "");
    fs::rename(stage, needle).unwrap();
}

fn assert_empty_refill(h: &mut R2NoopHarness) {
    let wire = refill_window(h);
    assert!(wire.contains(r#""s":0"#), "{wire}");
}

#[test]
fn bare_kernel_overflow_after_refill_recovers_hidden_staging_truncation() {
    let dir = TestDir::new("overflow-truncate-refill");
    let needle = dir.isolated_file("needle.txt", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let generation = h.st.generation;
    stage_empty(&dir, &needle);
    assert_empty_refill(&mut h);
    h.watch_core().flush();
    h.watch_core().drain();
    while h.rx.try_recv().is_ok() {}

    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 1, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");

    // The new listing has only seen an empty file.
    assert_empty_refill(&mut h);
    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation + 1, "{wire}");
    assert!(wire.is_empty(), "{wire}");
    h.close();
}

#[test]
fn delivered_destination_after_refill_retires_truncated_thumbnail() {
    let dir = TestDir::new("destination-truncate-refill");
    let needle = dir.isolated_file("needle.jpg", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let generation = h.st.generation;
    h.tb.thumbs = Arc::new(Thumbnailers::from_entries(
        &[(
            "jpeg.thumbnailer".into(),
            "[Thumbnailer Entry]\nExec=/usr/bin/false %i %o %s\nMimeType=image/jpeg;\n".into(),
        )],
        &h.tb.aliases,
    )).into();
    h.pool = thumbs::Pool::idle();
    let cache = Cache::at(dir.join(".thumbcache"));
    let identity = thumbreq::identity::Tag {
        token: "old-thumbnail".into(),
        path: needle.to_str().unwrap().into(),
        listing: generation,
    };
    let options = thumbreq::identity::Options { cache_only: false, refresh: false, identity: Some(identity) };
    thumbreq::thumb_rows(&mut h.out, &[0], &mut h.st, &h.tb, &h.pool, &cache, options);
    assert!(h.out.is_empty());
    let [job]: [thumbs::Job; 1] = h.pool.cancel_all().try_into().ok().expect("one in-flight thumbnail");
    assert_eq!(job.path, needle);

    stage_empty(&dir, &needle);
    assert_empty_refill(&mut h);
    h.watch_core().wait_touched(Path::new("needle.jpg"));
    let wire = h.drain_worker_delta();
    let mut completion = Vec::new();
    thumbreq::report_done(&mut completion, &mut h.st, &h.pool, thumbs::Done {
        replies: job.replies,
        path: job.path,
        mtime: job.mtime,
        trash_identity: job.trash_identity,
        result: thumbs::Outcome::Ready(dir.join(".old-thumbnail.png")),
        ms: 0.0,
        trace: None,
    });
    assert_eq!(h.st.generation, generation + 1, "{wire}{}", String::from_utf8_lossy(&completion));
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");
    assert!(completion.is_empty(), "{}", String::from_utf8_lossy(&completion));
    h.close();
}

#[test]
fn delivered_close_after_refill_refreshes_only_the_truncated_row() {
    for before in ["old", ""] {
        let dir = TestDir::new("close-truncate-refill");
        dir.isolated_file("needle.txt", before);
        let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
        let generation = h.st.generation;
        dir.isolated_write("needle.txt", "");
        assert_empty_refill(&mut h);
        h.watch_core().wait_touched(Path::new("needle.txt"));
        let wire = h.drain_worker_delta();
        let refresh = usize::from(!before.is_empty());
        assert_eq!(h.st.generation, generation + refresh as u64, "{before:?}: {wire}");
        assert_eq!(wire.matches(r#""t":"listed""#).count(), refresh, "{wire}");
        if refresh == 0 {
            assert!(wire.is_empty(), "{wire}");
        }
        h.close();
    }
}

#[test]
fn bare_kernel_overflow_after_warm_refill_reports_only_coverage() {
    let dir = TestDir::new("overflow-warm-refill");
    dir.isolated_file("needle.txt", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let generation = h.st.generation;
    assert!(refill_window(&mut h).contains(r#""s":3"#));

    inject_overflow(&h);
    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, generation, "{wire}");
    assert_eq!(wire.lines().count(), 1, "{wire}");
    assert!(wire.contains(r#""t":"searchcoverage""#), "{wire}");
    h.close();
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
