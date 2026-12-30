use super::{R2NoopHarness, TestDir};
use crate::backend::{events::Event, iomount, run, searchremap, searchreq, searchwalkhold, tagreadprobe, tags};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn added_tag_rewrite_after_new_query_corrects_off_page_membership() {
    added_tag_rewrite_after_new_query(true);
}

#[test]
fn added_tag_rewrite_after_new_query_with_same_membership_stays_silent() {
    added_tag_rewrite_after_new_query(false);
}

fn added_tag_rewrite_after_new_query(swap_membership: bool) {
    let dir = TestDir::new("query-during-tag-hold");
    let work = ["work".to_string()];
    for i in 0..51 {
        let path = dir.isolated_write(&format!("needle_{i:03}"), "");
        if i != 50 {
            tags::write_names(&path, &work).expect("tag a match");
        }
    }
    dir.dir("local");
    let noise = dir.isolated_write("local/scratch", "");
    let mut h = R2NoopHarness::open(&dir, "tag:work need", 5, false);
    h.settle_initial_tags();
    assert_eq!(h.st.search_session.as_ref().expect("open session").pending_rest_count(), 45);

    let hold = tagreadprobe::Hold::new(dir.path().to_path_buf());
    for (name, tagged) in [("needle_049", !swap_membership), ("needle_050", swap_membership)] {
        let file = dir.isolated_write(".incoming", "");
        if tagged {
            tags::write_names(&file, &work).expect("tag the replacement");
        }
        std::fs::rename(file, dir.join(name)).expect("atomically replace the entry");
    }
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    hold.wait();
    let session = h.st.search_session.as_mut().expect("open session");
    assert!(session.pending_delta.is_some());
    let newer = session.query(2, "tag:work needle", 5).expect("new generation answers");
    assert_eq!(newer.total, 50);
    assert!(session.pending_delta.is_none());
    searchreq::emit_session_answer(&mut h.out, &mut h.st, &h.tb, &h.pool, &newer);
    run::extend_search_listing(&mut h.st, usize::MAX);
    assert_eq!(h.st.listing.name(49), "needle_049");
    let stamp = h.st.generation;

    dir.assert_contains(&noise);
    std::fs::remove_file(noise).expect("delete an unrelated file");
    h.watch_core().wait_structural();
    let session = h.st.search_session.as_ref().expect("open session");
    let deadline = Instant::now() + Duration::from_secs(5);
    hold.release();
    while session.tags.added_pending("tag:work needle") {
        searchwalkhold::wait_landed(&h.rx, deadline.saturating_duration_since(Instant::now()));
    }
    let out = h.drain_worker_delta();
    let session = h.st.search_session.as_mut().expect("open session");
    session.poll_walked();
    assert!(session.re_answer_standing().is_none(), "the tag wake must not publish twice");

    run::extend_search_listing(&mut h.st, usize::MAX);
    assert_eq!(h.st.listing.len(), 50);
    if swap_membership {
        assert_eq!(h.st.listing.name(49), "needle_050", "the off-page match must be corrected");
        assert_search_result(&out);
        assert_off_page_remap(&mut h, stamp);
    } else {
        assert!(out.is_empty(), "unchanged membership stays silent: {out}");
        assert_eq!(h.st.generation, stamp);
        assert_eq!(h.st.listing.name(49), "needle_049");
    }
    h.close();
}

fn assert_search_result(out: &str) {
    assert_eq!(out.matches(r#""t":"listed""#).count(), 1, "{out}");
    let searched: Vec<_> = out.lines().filter(|line| line.contains(r#""t":"searched""#)).collect();
    assert_eq!(searched.len(), 1, "{out}");
    assert_eq!(crate::json::field_usize(searched[0], "gen"), Some(2), "{out}");
    assert_eq!(crate::json::field_usize(searched[0], "n"), Some(50), "{out}");
}

fn assert_off_page_remap(h: &mut R2NoopHarness, stamp: u64) {
    let remap = searchremap::answer(&mut h.st, 2, stamp as usize, &[48, 49], 49);
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), [48], "{remap}");
    let remap = flea::jsondoc::parse(&remap).expect("valid remap reply");
    assert_eq!(remap.get("ok"), Some(&flea::jsondoc::Json::Bool(true)));
    assert_eq!(remap.get("cursor"), Some(&flea::jsondoc::Json::Null));
}

#[test]
fn queued_tag_reads_publish_changed_off_page_membership() {
    queued_tag_reads(true);
}

#[test]
fn queued_tag_reads_keep_unchanged_membership_silent() {
    queued_tag_reads(false);
}

fn queued_tag_reads(swap_membership: bool) {
    let dir = TestDir::new("queued-tag-reads");
    let work = ["work".to_string()];
    for i in 0..51 {
        let path = dir.isolated_write(&format!("needle_{i:03}"), "");
        if i != 50 {
            tags::write_names(&path, &work).expect("tag a match");
        }
    }
    dir.dir("local");
    let noise = dir.isolated_write("local/scratch", "");

    let initial_read = tagreadprobe::Hold::new(dir.join("needle_000"));
    let mut h = R2NoopHarness::open(&dir, "tag:work zzzzzzzzz", 5, false);
    initial_read.wait();
    drop(initial_read);
    searchwalkhold::wait_landed(&h.rx, Duration::from_secs(5));
    h.send(Event::SearchWalked);

    let first_read = tagreadprobe::Hold::new(dir.join("needle_049"));
    for (name, tagged) in [("needle_049", !swap_membership), ("needle_050", swap_membership)] {
        let file = dir.isolated_write(".incoming", "");
        if tagged {
            tags::write_names(&file, &work).expect("tag the replacement");
        }
        std::fs::rename(file, dir.join(name)).expect("atomically replace the entry");
    }
    h.watch_core().wait_structural();
    h.drain_worker_delta();
    first_read.wait();

    let query = h.send(Event::Request(
        r#"{"c":"searchquery","query":"tag:work needle","gen":2,"count":5}"#.into(),
    ));
    assert_search_result(&query);
    assert_eq!(h.st.listing.len(), 5);
    run::extend_search_listing(&mut h.st, usize::MAX);
    assert_eq!(h.st.listing.len(), 50);
    assert_eq!(h.st.listing.name(49), "needle_049");
    let stamp = h.st.generation;

    let second_read = tagreadprobe::Hold::new(dir.join("local/fresh"));
    dir.isolated_write("local/fresh", "");
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty(), "queueing the read leaves the listing alone");
    first_read.release();
    second_read.wait();

    // The first read has installed its tags, but the worker reports the rewrite only when its queue drains.
    dir.assert_contains(&noise);
    std::fs::remove_file(noise).expect("delete an unrelated file");
    h.watch_core().wait_structural();
    let delta = h.drain_worker_delta();
    second_read.release();
    searchwalkhold::wait_landed(&h.rx, Duration::from_secs(5));
    let landing = h.send(Event::SearchWalked);

    run::extend_search_listing(&mut h.st, usize::MAX);
    assert_eq!(h.st.listing.len(), 50);
    let expected = if swap_membership { "needle_050" } else { "needle_049" };
    assert_eq!(h.st.listing.name(49), expected, "the off-page match must reflect the tag reads");
    assert!(landing.is_empty(), "the landing must not publish again: {landing}");
    if swap_membership {
        assert_search_result(&delta);
        assert_off_page_remap(&mut h, stamp);
    } else {
        assert!(delta.is_empty(), "unchanged membership stays silent: {delta}");
        assert_eq!(h.st.generation, stamp);
    }
    h.close();
}

#[test]
fn refused_remote_reset_probe_is_reported_once_and_never_queued() {
    let dir = TestDir::new("refused-nfs-reset");
    dir.file("needle", "");
    dir.dir("nas/sub");
    let h = R2NoopHarness::open(&dir, "needle", 40, false);
    let nas = dir.join("nas");
    let rel = "nas/sub";
    let probe = dir.join(rel);
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs server:/share rw\n",
        nas.display(),
    );
    assert!(iomount::is_remote(&probe, &body));
    dir.assert_contains(&nas);
    std::fs::set_permissions(&nas, std::fs::Permissions::from_mode(0o000)).expect("deny access to the probe parent");
    assert_eq!(std::fs::symlink_metadata(&probe).expect_err("reset probe is refused").kind(), std::io::ErrorKind::PermissionDenied);

    let session = h.st.search_session.as_ref().expect("open session");
    let core = Arc::clone(&session.watch.as_ref().expect("armed watch").core);
    core.flush();
    let _ = core.drain();
    let mut index = session.index.lock().expect("index");
    let probes = std::array::from_fn::<_, 3, _>(|_| {
        let epoch = index.partial_epoch;
        assert!(index.reset_tree(dir.path(), Path::new(rel), false, &body, Some(&core)));
        index.release_patch();
        (index.partial_epoch - epoch, core.drain().dirs.len())
    });
    drop(index);
    std::fs::set_permissions(&nas, std::fs::Permissions::from_mode(0o700)).expect("restore fixture access");
    h.close();
    assert_eq!(probes, [(1, 0), (0, 0), (0, 0)], "new refusals and queued paths per probe");
}

#[test]
fn tagged_destination_already_shown_stays_quiet_on_late_moved_to() {
    let dir = TestDir::new("tagged-late-moved-to");
    dir.dir("other");
    let path = dir.isolated_write("other/needle", "");
    tags::write_names(&path, &["work".to_string()]).expect("tag the destination");
    let mut h = R2NoopHarness::open(&dir, "tag:work needle", 10, false);
    h.settle_initial_tags();
    assert_eq!(h.st.listing.name(0), "other/needle");
    let stamp = h.st.generation;

    // The first directory scan already saw the completed rename before MOVED_TO was drained.
    h.watch_core().replay_moved_to(Path::new("other"), b"needle\0");
    let delta = h.drain_worker_delta();
    assert!(delta.is_empty(), "late move republished the destination: {delta}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.st.search_session.as_ref().unwrap().pending_delta.is_some() {
        searchwalkhold::wait_landed(&h.rx, deadline.saturating_duration_since(Instant::now()));
        let landed = h.send(Event::SearchWalked);
        assert!(landed.is_empty(), "tag reread republished the destination: {landed}");
    }
    assert_eq!(h.st.generation, stamp);
    h.close();
}

#[test]
fn hidden_stage_rename_back_refreshes_equal_facts_only_for_nonempty_destination() {
    assert_hidden_stage_rename_back(None);
}

#[test]
fn hidden_stage_rename_back_before_touch_cap_preserves_destination() {
    assert_hidden_stage_rename_back(Some(true));
}

#[test]
fn hidden_stage_rename_back_after_touch_cap_preserves_destination() {
    assert_hidden_stage_rename_back(Some(false));
}

fn assert_hidden_stage_rename_back(burst_after_rewrite: Option<bool>) {
    use crate::backend::{searchwatch::TOUCHED_CAP, windowreq};

    if burst_after_rewrite.is_some() {
        // Each create and close uses a queue slot, plus up to five staging events.
        let required = 2 * TOUCHED_CAP + 5;
        let capacity = std::fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok());
        if capacity.is_none_or(|capacity| capacity < required) {
            eprintln!("SKIP touch-cap saturation requires {required} queued events, found {capacity:?}");
            return;
        }
    }

    for (before_bytes, after_bytes) in [("", ""), ("old", "new")] {
        let dir = TestDir::new("hidden-stage-rename-back");
        let needle = dir.isolated_file("needle", before_bytes);
        let stage = dir.join(".stage");
        dir.dir("noise");
        let mut h = R2NoopHarness::open(&dir, "needle", 10, false);
        let stamp = h.st.generation;
        let (mut shown, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();

        let burst = || {
            let status = std::process::Command::new("sh")
                .args(["-c", r#"for path do : > "$path" || exit; done"#, "sh"])
                .args((0..TOUCHED_CAP).map(|i| format!("noise/item_{i:04}")))
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert!(status.success(), "fixture writer exited with {status}");
        };
        if burst_after_rewrite == Some(false) {
            burst();
        }
        std::fs::rename(&needle, &stage).unwrap();
        if before_bytes != after_bytes {
            dir.isolated_write(".stage", after_bytes);
        }
        std::fs::rename(&stage, &needle).unwrap();
        assert_eq!(std::fs::read(&needle).unwrap(), after_bytes.as_bytes());
        if burst_after_rewrite == Some(true) {
            burst();
        }

        // Model a filesystem timestamp tie from publication while checking the actual inode and size.
        let (current, _) = windowreq::window_metas(&mut h.st, 0, 1).unwrap();
        shown[0].mtime = current[0].mtime;
        shown[0].watch.as_mut().unwrap().ctime = current[0].watch.unwrap().ctime;
        assert!(shown == current, "staging preserves all other published facts");
        h.st.search_remap.window = Default::default();
        h.st.search_remap.window.record(stamp, 0, &shown);

        h.watch_core().flush();
        if burst_after_rewrite.is_some() {
            h.watch_core().assert_touch_cap_saturated();
        }
        let wire = h.drain_worker_delta();
        let expected = usize::from(before_bytes != after_bytes);
        assert_eq!(h.st.generation, stamp + expected as u64, "destination {before_bytes:?}: {wire}");
        assert_eq!(wire.matches(r#""t":"listed""#).count(), expected, "{wire}");
        assert!(h.drain_worker_delta().is_empty(), "one batch can only refresh once");
        h.close();
    }
}

#[test]
fn structural_comparison_checks_direct_hits_before_other_row_stats() {
    use crate::backend::searchdelta::{StructuralDelta, noop::try_suppress_delta};
    use crate::backend::{searchwatch::{Delta, RowTouch}, statx};

    let dir = TestDir::new("structural-comparison-stats");
    let names: Vec<_> = (0..20).map(|i| format!("needle_{i:02}")).collect();
    for name in &names {
        dir.isolated_file(name, if *name == names[0] { "" } else { "v" });
    }
    let mut h = R2NoopHarness::open(&dir, "needle", names.len(), false);
    let answer = h.st.search_session.as_mut().unwrap().re_answer_now().unwrap();

    for row in [0, names.len() - 1] {
        let delta = StructuralDelta {
            touches: Delta {
                touched: [names[row].clone().into()].into(),
                row_touches: [(names[row].clone().into(), RowTouch::Changed)].into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let calls = statx::calls::watch(dir.path());
        assert!(!try_suppress_delta(&mut h.st, &answer, &delta));
        for name in &names {
            assert!(calls.for_name(name).is_empty(), "direct hit at row {row} statted {name}");
        }
    }

    let delta = StructuralDelta {
        touches: Delta {
            touched: [names[0].clone().into()].into(),
            row_touches: [(names[0].clone().into(), RowTouch::Destination)].into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let calls = statx::calls::watch(dir.path());
    assert!(try_suppress_delta(&mut h.st, &answer, &delta));
    for name in &names {
        assert_eq!(calls.for_name(name).len(), 1, "comparison stats for {name}");
    }
    h.close();
}

#[test]
fn saturated_batch_checks_initial_rows_outside_the_latest_window() {
    use crate::backend::searchdelta::{StructuralDelta, noop::try_suppress_delta};
    use crate::backend::{searchwatch::Delta, windowreq};

    let dir = TestDir::new("saturated-earlier-head");
    dir.isolated_file("needle-a.txt", "");
    dir.isolated_file("needle-b.txt", "");
    let mut h = R2NoopHarness::open(&dir, "needle", 2, false);
    windowreq::write_window(&mut h.out, &mut h.st, 1, 1, &h.tb);
    let answer = h.st.search_session.as_mut().unwrap().re_answer_now().unwrap();
    let delta = StructuralDelta {
        touches: Delta { touched_all: true, ..Default::default() },
        ..Default::default()
    };
    assert!(!try_suppress_delta(&mut h.st, &answer, &delta));
    h.close();
}
