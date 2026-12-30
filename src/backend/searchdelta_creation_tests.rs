use super::{
    assert_thumbnail_retired_after, extend_search_listing, hold_thumbnail, refill_rows, refill_window,
    statx, windowreq, write_matches, R2NoopHarness, TestDir, ROW_CAP,
};
use std::{fs, os::unix::fs::MetadataExt, path::Path};

fn assert_temporary_hard_link_retires_thumbnail(shift: bool) {
    let dir = TestDir::new("temporary-hard-link");
    let needle = dir.isolated_file("needle.jpg", "old");
    dir.isolated_file("needle_z.jpg", "next");
    dir.dir("noise");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let job = hold_thumbnail(&mut h, &dir, &needle);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.has_unchanged_inode(1, &needle, &shown[0]));
    if shift {
        assert!(extend_search_listing(&mut h.st, 2));
        assert!(refill_rows(&mut h, 1, 1).contains("needle_z.jpg"));
        let cache = &h.st.search_session.as_ref().unwrap().row_cache;
        assert!(!cache.has_unchanged_inode(1, &needle, &shown[0]));
    }

    assert_eq!(fs::metadata(&needle).unwrap().nlink(), 1);
    let alias = "noise/other";
    fs::hard_link(&needle, dir.join(alias)).unwrap();
    dir.isolated_write(alias, "");
    fs::remove_file(dir.join(alias)).unwrap();
    assert_eq!(fs::metadata(&needle).unwrap().nlink(), 1);
    h.watch_core().wait_touched(Path::new(alias));

    let wire = h.drain_worker_delta();
    if shift {
        assert!(refill_window(&mut h).contains(r#""s":0"#));
    }
    assert_thumbnail_retired_after(h, &dir, job, &wire);
    if !shift {
        assert!(wire.contains(r#""s":0"#), "{wire}");
    }
}

#[test]
fn temporary_hard_link_retires_thumbnail_after_shift() {
    assert_temporary_hard_link_retires_thumbnail(true);
}

#[test]
fn temporary_hard_link_retires_armed_thumbnail_without_refill() {
    assert_temporary_hard_link_retires_thumbnail(false);
}

#[test]
fn cold_query_switch_ignores_close_from_previous_query() {
    let dir = TestDir::new("cold-query-switch");
    dir.dir("logs");
    let old = dir.isolated_file("logs/zzzzzz.log", "old");
    write_matches(&dir, ROW_CAP, "txt", None);
    let mut h = R2NoopHarness::open(&dir, "zzzzzz", 1, false);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    let session = h.st.search_session.as_mut().unwrap();
    assert!(session.row_cache.has_unchanged_inode(1, &old, &shown[0]));

    let answer = session.query(2, "needle_", ROW_CAP).unwrap();
    crate::backend::searchreq::emit_session_answer(&mut h.out, &mut h.st, &h.tb, &h.pool, &answer);
    assert_eq!(h.st.generation, 2);
    assert_eq!(h.st.listing.len(), ROW_CAP);
    let names: Vec<_> = (0..ROW_CAP).map(|row| h.st.listing.name(row).to_owned()).collect();
    assert!(names.iter().all(|name| name.starts_with("needle_")));
    let misses = |h: &R2NoopHarness| h.st.search_session.as_ref().unwrap().row_cache.misses;
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.rendered(&h.st.base.join(&names[0])).is_none());

    dir.isolated_write("logs/zzzzzz.log", "new");
    assert!(refill_rows(&mut h, 0, ROW_CAP).contains(&names[ROW_CAP - 1]));
    h.watch_core().wait_touched(Path::new("logs/zzzzzz.log"));

    let before = misses(&h);
    let calls = statx::calls::watch(dir.path());
    let wire = h.drain_worker_delta();
    let listed = wire.matches(r#""t":"listed""#).count();
    let stats: usize = names.iter().map(|name| calls.for_name(name).len()).sum();
    assert_eq!((h.st.generation, listed, misses(&h) - before, stats), (2, 0, 0, 0));
    assert!(wire.is_empty(), "{wire}");
    h.close();
}
