use super::{R2NoopHarness, TestDir};
use crate::backend::{iomount, run, searchremap, searchreq, searchwalkhold, tagreadprobe, tags};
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
        let path = dir.file(&format!("needle_{i:03}"), "");
        if i != 50 {
            tags::write_names(&path, &work).expect("tag a match");
        }
    }
    dir.dir("local");
    let noise = dir.file("local/scratch", "");
    let mut h = R2NoopHarness::open(&dir, "tag:work need", 5, false);
    h.settle_initial_tags();
    assert_eq!(h.st.search_session.as_ref().expect("open session").pending_rest_count(), 45);

    let hold = tagreadprobe::Hold::new(dir.path().to_path_buf());
    for (name, tagged) in [("needle_049", !swap_membership), ("needle_050", swap_membership)] {
        let file = dir.file(".incoming", "");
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
        assert_eq!(out.matches(r#""t":"listed""#).count(), 1, "{out}");
        let searched: Vec<_> = out.lines().filter(|line| line.contains(r#""t":"searched""#)).collect();
        assert_eq!(searched.len(), 1, "{out}");
        assert_eq!(crate::json::field_usize(searched[0], "gen"), Some(2), "{out}");
        assert_eq!(crate::json::field_usize(searched[0], "n"), Some(50), "{out}");
        let remap = searchremap::answer(&mut h.st, 2, stamp as usize, &[48, 49], 49);
        assert_eq!(crate::json::field_usize_array(&remap, "rows"), [48], "{remap}");
        let remap = flea::jsondoc::parse(&remap).expect("valid remap reply");
        assert_eq!(remap.get("ok"), Some(&flea::jsondoc::Json::Bool(true)));
        assert_eq!(remap.get("cursor"), Some(&flea::jsondoc::Json::Null));
    } else {
        assert!(out.is_empty(), "unchanged membership stays silent: {out}");
        assert_eq!(h.st.generation, stamp);
        assert_eq!(h.st.listing.name(49), "needle_049");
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
