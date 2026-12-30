use super::{
    assert_thumbnail_retired_after, extend_search_listing, hold_thumbnail, refill_rows, refill_window,
    statx, windowreq, write_matches, R2NoopHarness, TestDir, ROW_CAP,
};
use crate::backend::searchdelta::{apply_meta_delta, DeltaOutcome};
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

fn assert_alias_reuse_retires_thumbnail(depart_after_drain: bool, moved: bool) {
    let dir = TestDir::new("alias-name-reuse");
    let needle = dir.isolated_file("needle.jpg", "old");
    dir.isolated_file("needle_z.jpg", "next");
    dir.dir("noise");
    let alias = "noise/other";
    if depart_after_drain {
        // Keep membership stable so the surviving arrival still produces a Meta outcome.
        dir.isolated_file(alias, "occupied");
    }
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let job = hold_thumbnail(&mut h, &dir, &needle);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.has_unchanged_inode(1, &needle, &shown[0]));
    assert!(extend_search_listing(&mut h.st, 2));
    assert!(refill_rows(&mut h, 1, 1).contains("needle_z.jpg"));
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(!cache.has_unchanged_inode(1, &needle, &shown[0]));

    if depart_after_drain {
        let stage = dir.join("noise/.stage");
        fs::hard_link(&needle, &stage).unwrap();
        fs::rename(stage, dir.join(alias)).unwrap();
    } else {
        fs::hard_link(&needle, dir.join(alias)).unwrap();
    }
    dir.isolated_write(alias, "");
    let depart = || {
        if moved {
            fs::rename(dir.join(alias), dir.join("noise/.away")).unwrap();
        } else {
            fs::remove_file(dir.join(alias)).unwrap();
        }
    };
    if !depart_after_drain {
        depart();
    }
    h.watch_core().wait_touched(Path::new(alias));
    let token = h.token();
    let session = h.st.search_session.as_mut().unwrap();
    let DeltaOutcome::Meta(delta) = session.apply_watch_token_outcome(token) else {
        panic!("unchanged membership must produce a metadata delta");
    };

    if depart_after_drain {
        assert_eq!(fs::metadata(dir.join(alias)).unwrap().nlink(), 2);
        depart();
    }
    let replacement = fs::metadata(dir.isolated_write(alias, "unrelated")).unwrap();
    assert_eq!(replacement.nlink(), 1);
    assert_ne!(replacement.ino(), fs::metadata(&needle).unwrap().ino());
    apply_meta_delta(&mut h.out, &mut h.st, &h.tb, &h.pool, delta);
    let wire = String::from_utf8(std::mem::take(&mut h.out)).unwrap();
    assert!(refill_window(&mut h).contains(r#""s":0"#));
    assert_thumbnail_retired_after(h, &dir, job, &wire);
}

#[test]
fn deleted_arrival_reused_before_publication_retires_thumbnail() {
    assert_alias_reuse_retires_thumbnail(false, false);
}

#[test]
fn moved_arrival_reused_before_publication_retires_thumbnail() {
    assert_alias_reuse_retires_thumbnail(false, true);
}

#[test]
fn arrival_deleted_after_drain_and_reused_retires_thumbnail() {
    assert_alias_reuse_retires_thumbnail(true, false);
}

#[test]
fn arrival_moved_after_drain_and_reused_retires_thumbnail() {
    assert_alias_reuse_retires_thumbnail(true, true);
}

#[test]
fn temporary_hard_link_refreshes_armed_empty_row_that_gained_bytes() {
    let dir = TestDir::new("empty-row-alias-write");
    let needle = dir.isolated_file("needle.txt", "");
    dir.dir("noise");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    assert_eq!(shown[0].size, 0);
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.has_unchanged_inode(1, &needle, &shown[0]));
    let alias = "noise/other";
    fs::hard_link(&needle, dir.join(alias)).unwrap();
    dir.isolated_write(alias, "new");
    fs::remove_file(dir.join(alias)).unwrap();
    h.watch_core().wait_touched(Path::new(alias));

    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, 2, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");
    let rows = wire.lines().find(|line| line.contains(r#""t":"rows""#)).unwrap();
    assert!(rows.contains(r#""s":3"#), "{wire}");
    h.close();
}

#[test]
fn armed_empty_row_ignores_unrelated_close_without_stats() {
    let dir = TestDir::new("empty-row-unrelated-close");
    let needle = dir.isolated_file("needle.txt", "");
    dir.dir("noise");
    dir.isolated_file("noise/other", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
    let cache = &h.st.search_session.as_ref().unwrap().row_cache;
    assert!(cache.has_unchanged_inode(1, &needle, &shown[0]));
    for after_empty_close in [false, true] {
        if after_empty_close {
            let status = std::process::Command::new("sh")
                .args(["-c", r#"exec 3<> "$1""#, "sh"])
                .arg(&needle)
                .status().unwrap();
            assert!(status.success(), "{status}");
            h.watch_core().wait_touched(Path::new("needle.txt"));
            assert!(h.drain_worker_delta().is_empty());
        }
        dir.isolated_write("noise/other", "new");
        h.watch_core().wait_touched(Path::new("noise/other"));

        let calls = statx::calls::watch(dir.path());
        assert!(h.drain_worker_delta().is_empty());
        assert_eq!(h.st.generation, 1);
        assert!(calls.for_name("needle.txt").is_empty());
    }
    h.close();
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

#[test]
fn outside_hard_link_refreshes_previously_evicted_empty_row() {
    let dir = TestDir::new("evicted-empty-row");
    let outside = TestDir::new("outside-search-scope");
    let needle = dir.isolated_file("needle.txt", "");
    dir.isolated_file("unrelated", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", 1, false);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, 1).expect("published row metadata");
    assert_eq!(shown[0].size, 0);
    let cache = |h: &R2NoopHarness| h.st.search_session.as_ref()
        .is_some_and(|session| session.row_cache.has_unchanged_inode(1, &needle, &shown[0]));
    assert!(cache(&h));

    let status = std::process::Command::new("sh")
        .args(["-c", r#"exec 3<> "$1""#, "sh"])
        .arg(&needle)
        .status().expect("close without writing");
    assert!(status.success(), "{status}");
    h.watch_core().wait_touched(Path::new("needle.txt"));
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, 1);
    assert!(!cache(&h), "the writable close evicted the published entry");

    let link = outside.join("alias");
    fs::hard_link(&needle, &link).expect("link outside search scope");
    outside.isolated_write("alias", "new");
    fs::remove_file(link).expect("unlink outside search scope");
    assert_eq!(fs::metadata(&needle).expect("displayed inode").len(), 3);
    dir.isolated_write("unrelated", "new");
    h.watch_core().wait_touched(Path::new("unrelated"));

    let wire = h.drain_worker_delta();
    assert_eq!(h.st.generation, 2, "{wire}");
    assert_eq!(wire.matches(r#""t":"listed""#).count(), 1, "{wire}");
    let rows = wire.lines().find(|line| line.contains(r#""t":"rows""#)).expect("refreshed rows");
    assert!(rows.contains(r#""s":3"#), "{wire}");
    h.close();
}

fn unlinked_alias(outside: &TestDir, path: &Path) -> fs::File {
    let link = outside.path().join(path.file_name().expect("row name"));
    fs::hard_link(path, &link).expect("link outside search scope");
    let file = fs::File::open(&link).expect("hold alias open");
    fs::remove_file(link).expect("unlink before publishing the row");
    file
}

enum InodeLoss {
    WriteBurst,
    QuietBurst,
    Rename,
}

fn lose_coverage_after_empty_eviction(loss: InodeLoss) {
    use std::os::fd::AsRawFd;

    let dir = TestDir::new("lost-empty-row");
    let outside = TestDir::new("outside-search-scope");
    let mut paths = vec![dir.isolated_file("needle.txt", "")];
    let quiet = matches!(loss, InodeLoss::QuietBurst);
    let aliases = quiet.then(|| {
        paths.push(dir.isolated_file("needle_z.txt", ""));
        paths.iter().map(|path| unlinked_alias(&outside, path)).collect::<Vec<_>>()
    });
    dir.isolated_file("unrelated", "old");
    let mut h = R2NoopHarness::open(&dir, "needle", paths.len(), false);
    let (shown, _) = windowreq::window_metas(&mut h.st, 0, paths.len()).expect("published row metadata");
    assert_eq!(shown.len(), paths.len());
    assert!(shown.iter().all(|row| row.size == 0));
    let status = std::process::Command::new("sh")
        .args(["-ec", r#"for path do (exec 3<> "$path"); done"#, "sh"])
        .args(&paths)
        .status().expect("close without writing");
    assert!(status.success(), "{status}");
    for path in &paths {
        h.watch_core().wait_touched(Path::new(path.file_name().expect("row name")));
    }
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, 1);
    let cache = &h.st.search_session.as_ref().expect("open session").row_cache;
    for (path, row) in paths.iter().zip(&shown) {
        assert!(cache.inode_path_covered(path), "the inode watch survived the quiet close");
        assert!(!cache.has_unchanged_inode(1, path, row), "the cached entry was evicted");
    }

    let needle = &paths[0];
    if let Some(aliases) = aliases {
        // Distinct unlinked inodes defeat coalescing without changing the published timestamps or link counts.
        let alias_paths: Vec<_> = aliases.iter().map(|file| format!("/proc/self/fd/{}", file.as_raw_fd())).collect();
        for _ in 0..4097 {
            for alias in &alias_paths {
                fs::OpenOptions::new().write(true).open(alias).expect("close an unchanged inode through its alias");
            }
        }
    } else {
        let link = outside.join("alias");
        fs::hard_link(needle, &link).expect("link outside search scope");
        if matches!(loss, InodeLoss::Rename) {
            outside.isolated_write("alias", "new");
            fs::rename(link, outside.join("renamed")).expect("rename the alias outside search scope");
        } else {
            // MODIFY and CLOSE_WRITE alternate on the same inode, filling 16 reads of 8 KiB.
            let status = std::process::Command::new("sh")
                .args(["-ec", r#"i=0; while [ "$i" -lt 4097 ]; do printf new > "$1"; i=$((i + 1)); done"#, "sh"])
                .arg(&link)
                .status().expect("fill the separate inode queue");
            assert!(status.success(), "{status}");
            fs::remove_file(link).expect("unlink outside search scope");
        }
    }
    assert_eq!(fs::metadata(needle).expect("displayed inode").len(), if quiet { 0 } else { 3 });
    dir.isolated_write("unrelated", "new");
    h.watch_core().wait_touched(Path::new("unrelated"));

    let token = h.token();
    let session = h.st.search_session.as_mut().expect("open session");
    let DeltaOutcome::Meta(delta) = session.apply_watch_token_outcome(token) else {
        panic!("outside writes must leave only a recursive metadata touch");
    };
    assert!(!delta.kernel_overflow && !delta.failed);
    assert_eq!(delta.touched.len(), 1);
    assert!(delta.touched.contains(Path::new("unrelated")));
    let calls = statx::calls::watch(dir.path());
    apply_meta_delta(&mut h.out, &mut h.st, &h.tb, &h.pool, delta);
    let wire = String::from_utf8(std::mem::take(&mut h.out)).expect("refreshed wire");
    let listings = wire.matches(r#""t":"listed""#).count();
    let count_stats = |calls: &statx::calls::Watch| paths.iter().map(|path| {
        calls.for_name(path.file_name().expect("row name").to_str().expect("fixture name")).len()
    }).sum::<usize>();
    let recheck_stats = count_stats(&calls);
    drop(calls);
    eprintln!("generation={} listings={listings} recheck_stats={recheck_stats}", h.st.generation);
    if quiet {
        let cache = &h.st.search_session.as_ref().expect("open session").row_cache;
        assert!(paths.iter().all(|path| !cache.inode_path_covered(path)));
        assert!(wire.is_empty(), "{wire}");
        dir.isolated_write("unrelated", "again");
        h.watch_core().wait_touched(Path::new("unrelated"));
        let calls = statx::calls::watch(dir.path());
        let wire = h.drain_worker_delta();
        let quiet_stats = count_stats(&calls);
        eprintln!("post-loss refreshes={} listed_path_stats={quiet_stats}", wire.matches(r#""t":"listed""#).count());
        assert!(wire.is_empty(), "{wire}");
        assert_eq!((h.st.generation, quiet_stats), (1, 0));
        assert!(recheck_stats > 0, "the first post-loss close must recheck the evicted empty row");
    } else {
        let rows = wire.lines().find(|line| line.contains(r#""t":"rows""#)).unwrap_or_default();
        assert_eq!((h.st.generation, listings, rows.contains(r#""s":3"#)), (2, 1, true), "{wire}");
    }
    h.close();
}

#[test]
fn lost_inode_queue_refreshes_previously_evicted_empty_row() {
    lose_coverage_after_empty_eviction(InodeLoss::WriteBurst);
}

#[test]
fn unchanged_evicted_empty_row_stays_quiet_after_loss_recheck() {
    lose_coverage_after_empty_eviction(InodeLoss::QuietBurst);
}

#[test]
fn outside_hard_link_rename_refreshes_previously_evicted_empty_row() {
    lose_coverage_after_empty_eviction(InodeLoss::Rename);
}

#[path = "searchdelta_arrival_followup_tests.rs"]
mod follow_up;
