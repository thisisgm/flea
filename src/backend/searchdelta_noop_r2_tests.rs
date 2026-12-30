// Round-2 no-op delta regressions: tag rewrite peek, deep-scroll lazy rest skip, and temp directory churn.
use super::*;
use crate::backend::events::Event;
use crate::backend::searchjobs::Gate;
use crate::backend::state::{State, Tables};
use crate::backend::testdir::TestDir;
use crate::backend::thumbs::Pool;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "searchdelta_noop_r6_tests.rs"]
mod round6;

pub(super) fn queue_can_hold(required: usize, fixture: &str) -> bool {
    let capacity = std::fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok());
    if capacity.is_none_or(|capacity| capacity < required) {
        eprintln!("SKIP {fixture} requires {required} queued events, found {capacity:?}");
        return false;
    }
    true
}

struct R2NoopHarness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl R2NoopHarness {
    fn open(root: &TestDir, query: &str, count: usize, hidden: bool) -> Self {
        let (events, rx) = crate::backend::events::channel();
        let scope = root.path().to_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut session = loop {
            let mut s = Session::open_async(scope, scope, hidden, events.clone());
            s.join_walk();
            if s.partial_reason() != Some("watch_failed") || Instant::now() >= deadline {
                break s;
            }
            s.close();
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(session.partial_reason(), None, "watch must arm cleanly");
        let tb = Tables::load();
        let (results, _done) = channel();
        let pool = Pool::new(
            1,
            results,
            root.dir(".thumbs-tmp"),
            Arc::clone(&tb.aliases),
            Arc::clone(&tb.thumbs),
        );
        let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
        let answer = session.query(1, query, count).unwrap();
        st.search_session = Some(session);
        let mut out = Vec::new();
        super::super::searchreq::emit_session_answer(&mut out, &mut st, &tb, &pool, &answer);
        out.clear();
        while rx.try_recv().is_ok() {}
        Self {
            st,
            tb,
            pool,
            gate: Gate::default(),
            events,
            rx,
            buffered: VecDeque::new(),
            out,
        }
    }

    fn settle_initial_tags(&mut self) {
        let session = self.st.search_session.as_mut().expect("open session");
        session.tags.wait_read();
        session.poll_walked();
        // The first answer can already be whole when the tag worker finishes early.
        if let Some(answer) = session.re_answer_standing() {
            assert!(!answer.walking, "the initial tag read is complete");
            crate::backend::searchreq::emit_session_answer(&mut self.out, &mut self.st, &self.tb, &self.pool, &answer);
        }
    }

    fn token(&self) -> usize {
        self.st.search_session.as_ref().unwrap().watch_token()
    }

    fn watch_core(&self) -> &crate::backend::searchwatch::Core {
        &self.st.search_session.as_ref().unwrap().watch.as_ref().unwrap().core
    }

    fn drain_worker_delta(&mut self) -> String {
        self.send(Event::SearchDelta(self.token()))
    }

    fn send(&mut self, event: Event) -> String {
        self.out.clear();
        let _ = self.gate.route(
            event,
            &mut self.st,
            &mut self.out,
            &self.tb,
            &self.pool,
            &self.events,
            &mut self.buffered,
            false,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.gate.busy() || !self.buffered.is_empty() {
            let next = if let Some(ev) = self.buffered.pop_front() {
                ev
            } else {
                let rem = deadline.saturating_duration_since(Instant::now());
                self.rx.recv_timeout(rem).expect("SearchReady must arrive")
            };
            let _ = self.gate.route(
                next,
                &mut self.st,
                &mut self.out,
                &self.tb,
                &self.pool,
                &self.events,
                &mut self.buffered,
                false,
            );
        }
        String::from_utf8(std::mem::take(&mut self.out)).unwrap()
    }

    fn close(mut self) {
        let _ = self.gate.route(
            Event::Request(r#"{"c":"searchclose"}"#.into()),
            &mut self.st,
            &mut self.out,
            &self.tb,
            &self.pool,
            &self.events,
            &mut self.buffered,
            false,
        );
        if let Some(s) = self.st.search_session.take() {
            s.close();
        }
    }
}

#[test]
fn deep_scroll_past_5000_suppresses_unrelated_deltas_and_preserves_order_and_remap() {
    let dir = TestDir::new("noop-r2-deep-scroll");
    dir.dir("cache");
    for i in 0..10_000 {
        dir.file(&format!("needle_{i:05}.txt"), "v");
    }
    let mut h = R2NoopHarness::open(&dir, "needle_", 40, false);
    let g1 = h.st.generation;
    assert_eq!(h.st.listing.len(), 40);

    // Scroll past row 5,000 (crossing the old 4,096 cap) and verify unrelated creates stay silent.
    assert!(super::super::run::extend_search_listing(&mut h.st, 5_040));
    let adopted = h.st.listing.len();
    assert!((5_040..10_000).contains(&adopted), "adopted={adopted}");

    std::fs::write(dir.join("cache/5000.tmp"), "a").unwrap();
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty(), "unrelated create at deep scroll must suppress");
    assert_eq!(h.st.generation, g1);
    assert_eq!(h.st.window_start(usize::MAX), 10_000);

    std::fs::write(dir.join("cache/5001.tmp"), "b").unwrap();
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty(), "second unrelated create at deep scroll must suppress");
    assert_eq!(h.st.generation, g1);

    // Delete a matching row while rest carries a lazy skip, then remap a row past `adopted` (e.g. row 8,000).
    let row_8000_before = "needle_08000.txt";
    std::fs::remove_file(dir.join("needle_00000.txt")).unwrap();
    h.watch_core().wait_structural();
    let del_out = h.drain_worker_delta();
    assert!(del_out.contains(r#""n":9999"#), "{del_out}");
    assert!(h.st.generation > g1);

    let remap = super::super::searchremap::answer(&mut h.st, 1, g1 as usize, &[10, 8_000], 8_000);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![9, 7_999]);
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(7_999));
    assert!(super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 9_999);
    assert_eq!(h.st.listing.name(7_999), row_8000_before);
    h.close();
}

#[test]
fn unrelated_temp_directory_create_and_delete_suppress_while_matching_dir_delete_emits() {
    let dir = TestDir::new("noop-r2-temp-dirs");
    dir.dir(".cache");
    for i in 0..40 {
        dir.file(&format!("needle_{i:02}.txt"), "v");
    }
    dir.dir("match_dir");
    dir.file("match_dir/needle_inside.txt", "v");

    let mut h = R2NoopHarness::open(&dir, "needle_", 20, true);
    let g1 = h.st.generation;

    // 1. Create a temp directory with unrelated files under .cache -> suppressed.
    let tmp_dir = dir.join(".cache/bg_dir_1");
    std::fs::create_dir(&tmp_dir).unwrap();
    std::fs::write(tmp_dir.join("scratch_a.bin"), "1").unwrap();
    std::fs::write(tmp_dir.join("scratch_b.bin"), "2").unwrap();
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty(), "unrelated temp dir create must suppress");
    assert_eq!(h.st.generation, g1);

    // 2. Delete that temp directory and its unrelated children -> suppressed.
    std::fs::remove_dir_all(&tmp_dir).unwrap();
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty(), "unrelated temp dir delete must suppress");
    assert_eq!(h.st.generation, g1);

    // 3. Delete a directory containing a matching file -> MUST emit.
    std::fs::remove_dir_all(dir.join("match_dir")).unwrap();
    h.watch_core().wait_structural();
    let out = h.drain_worker_delta();
    assert!(out.contains(r#""n":40"#), "deleting dir with matching child must emit: {out}");
    assert!(h.st.generation > g1);
    h.close();
}

#[test]
fn tag_rewrite_pending_is_not_consumed_by_suppression_check() {
    let dir = TestDir::new("noop-r2-tag-peek");
    dir.dir("cache");
    dir.file("needle_a.txt", "v");
    let mut h = R2NoopHarness::open(&dir, "tag:work needle", 20, false);

    h.settle_initial_tags();

    // Simulate a tag rewrite landing between re_answer_now() and publish_delta_answer().
    let answer = h.st.search_session.as_mut().unwrap().re_answer_now().unwrap();
    h.st.search_session.as_ref().unwrap().tags.mark_rewritten_for_test();
    let delta = StructuralDelta::default();
    let mut out = Vec::new();
    publish_delta_answer(&mut out, &mut h.st, &h.tb, &h.pool, &answer, &delta);
    assert!(!out.is_empty(), "pending tag rewrite must not suppress");

    // The queued SearchWalked -> re_answer_standing() MUST still see rewrite_due() == true!
    assert!(
        h.st.search_session.as_mut().unwrap().re_answer_standing().is_some(),
        "suppression check must peek rewrite_pending without consuming rewrite_due"
    );
    h.close();
}

#[test]
fn proto_search_remap_preserves_source_stamp_and_off_window_rows() {
    match crate::backend::proto::parse_request(
        r#"{"c":"searchremap","gen":7,"from":12,"rows":[0,900],"cursor":900}"#,
    ) {
        crate::backend::proto::Request::SearchRemap {
            r#gen,
            from,
            rows,
            cursor,
        } => {
            assert_eq!((r#gen, from, cursor), (7, 12, 900));
            assert_eq!(rows, [0, 900]);
        }
        _ => panic!("searchremap must parse as its own request"),
    }
}

#[test]
fn round4_window_serves_previous_rows_during_tag_hold() {
    let dir = TestDir::new("window-during-tag-hold");
    for i in 0..500 {
        let path = dir.file(&format!("needle_{i:03}"), "");
        crate::backend::tags::write_names(&path, &["work".into()]).unwrap();
    }
    let mut h = R2NoopHarness::open(&dir, "tag:work needle", 40, false);
    h.settle_initial_tags();
    assert_eq!(h.st.search_session.as_ref().expect("open session").pending_rest_count(), 460);
    let older = h.st.generation;
    crate::backend::searchremap::freeze(&mut h.st);
    let session = h.st.search_session.as_mut().expect("open session");
    let current = session.re_answer_now().expect("same standing query");
    crate::backend::searchreq::emit_session_answer(&mut h.out, &mut h.st, &h.tb, &h.pool, &current);
    assert_eq!(h.st.search_remap.unsent(older), 460);
    let stamp = h.st.generation;
    assert_eq!(h.st.listing.len(), 40);

    let hold = crate::backend::tagreadprobe::Hold::new(dir.join("needle_untagged"));
    dir.file("needle_untagged", "");
    h.watch_core().wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    hold.wait();
    assert!(h.st.search_session.as_ref().unwrap().pending_delta.is_some());
    for offset in [200, 499] {
        crate::backend::run::extend_search_listing(&mut h.st, offset + 1);
        let mut out = Vec::new();
        crate::backend::run::write_window(&mut out, &mut h.st, offset, 1, &h.tb);
        let line = String::from_utf8(out).unwrap();
        assert_eq!(crate::json::field_usize(&line, "start"), Some(offset), "{line}");
        assert!(line.contains(&format!(r#""n":"needle_{offset:03}""#)), "{line}");
    }
    let session = h.st.search_session.as_mut().unwrap();
    hold.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    let answer = loop {
        if let Some(answer) = session.re_answer_standing() { break answer; }
        crate::backend::searchwalkhold::wait_landed(&h.rx, deadline.saturating_duration_since(Instant::now()));
    };
    assert!(session.pending_delta.is_none());
    assert!(answer.watch_delta.is_some());
    assert_eq!(answer.total, 500);
    let mut out = Vec::new();
    publish_answer(&mut out, &mut h.st, &h.tb, &h.pool, &answer);
    assert!(out.is_empty(), "untagged arrivals stay silent");
    assert_eq!(h.st.generation, stamp);
    let remap = crate::backend::searchremap::answer(&mut h.st, 1, older as usize, &[499], 499);
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), [499], "{remap}");
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(499), "{remap}");
    h.close();
}

#[test]
fn round5_refused_nfs_snapshot_stays_out_of_local_watch_retries() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new("refused-nested-nfs");
    dir.dir("local");
    dir.isolated_write("needle", "");
    dir.isolated_write(".hidden", "nas\n");
    let denied = dir.dir("nas/denied");
    dir.assert_contains(&denied);
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).expect("deny directory reads");
    assert_eq!(std::fs::read_dir(&denied).expect_err("real read refusal").kind(), std::io::ErrorKind::PermissionDenied);

    let mut h = R2NoopHarness::open(&dir, "needle", 40, false);
    let session = h.st.search_session.as_mut().expect("open session");
    session.sync_refreshed_body();
    session.body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs server:/share rw\n",
        dir.join("nas").display(),
    );
    assert!(crate::backend::iomount::is_remote(&denied, &session.body));

    let apply = |h: &mut R2NoopHarness| {
        h.watch_core().wait_structural();
        let token = h.token();
        let before = crate::backend::iomount::test_calls();
        let mut out = Vec::new();
        on_delta(&mut out, &mut h.st, &h.tb, &h.pool, token);
        let reads = crate::backend::iomount::test_calls() - before;
        (String::from_utf8(out).expect("wire output"), reads)
    };
    let epoch = |h: &R2NoopHarness| {
        h.st.search_session.as_ref().expect("open session").index.lock().expect("index").partial_epoch
    };

    let before = epoch(&h);
    dir.isolated_write(".hidden", "");
    let (initial, reads) = apply(&mut h);
    assert!(reads > 1, "the reveal reads the nested snapshot");
    assert_eq!(initial.matches(r#""t":"listed""#).count(), 1, "{initial}");
    assert!(initial.contains(r#""partial_reason":"unreadable""#), "{initial}");
    assert_eq!(epoch(&h), before + 1);

    let mut noise = Vec::new();
    for i in 0..6 {
        dir.isolated_write(&format!("local/unrelated_{i}"), "");
        let (out, reads) = apply(&mut h);
        noise.push((out.is_empty(), reads, epoch(&h) - before));
    }

    dir.isolated_write("local/needle2", "");
    let (matched, _) = apply(&mut h);
    assert_eq!(matched.matches(r#""t":"listed""#).count(), 1, "{matched}");
    assert!(matched.contains("local/needle2"), "{matched}");
    h.close();
    assert_eq!(noise, [(true, 1, 1); 6], "each edit stays quiet and reads only its local parent");
}

#[path = "searchdelta_overflow_tests.rs"]
mod overflow;
