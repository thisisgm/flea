// Regressions for suppressing no-op structural watch deltas while preserving index, rest, and remap invariants.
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

struct NoopHarness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl NoopHarness {
    fn open(root: &TestDir, query: &str, count: usize) -> Self {
        let (events, rx) = crate::backend::events::channel();
        let scope = root.path().to_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut session = loop {
            let mut s = Session::open_async(scope, scope, false, events.clone());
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

    fn token(&self) -> usize {
        self.st.search_session.as_ref().unwrap().watch_token()
    }

    fn watch_core(&self) -> &crate::backend::searchwatch::Core {
        &self.st.search_session.as_ref().unwrap().watch.as_ref().unwrap().core
    }

    fn wait_structural(&self) {
        self.watch_core().wait_structural();
    }

    fn drain_worker_delta(&mut self) -> String {
        self.out.clear();
        let token = self.token();
        let _ = self.gate.route(
            Event::SearchDelta(token),
            &mut self.st,
            &mut self.out,
            &self.tb,
            &self.pool,
            &self.events,
            &mut self.buffered,
            false,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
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
fn unrelated_create_rename_delete_suppresses_emission_but_keeps_index_fresh() {
    let dir = TestDir::new("noop-unrelated-crud");
    dir.dir("cache");
    for i in 0..80 {
        dir.file(&format!("needle_{i:03}.txt"), "a");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 20);
    let gen_before = h.st.generation;
    let epoch_before = super::super::searchremap::session_epoch(&h.st).unwrap();

    // 1. Create an unrelated file (worker path).
    let f1 = dir.join("cache/bg_state_1.tmp");
    std::fs::write(&f1, "1").unwrap();
    h.wait_structural();
    let out = h.drain_worker_delta();
    assert!(out.is_empty(), "unrelated create must not emit: {out}");
    assert_eq!(h.st.generation, gen_before);
    assert!(super::super::searchremap::session_epoch(&h.st).unwrap() > epoch_before);

    // 2. Atomic rename to another unrelated name (synchronous on_delta path).
    let f2 = dir.join("cache/bg_state_2.dat");
    std::fs::rename(&f1, &f2).unwrap();
    h.wait_structural();
    let mut sync_out = Vec::new();
    let token = h.token();
    on_delta(&mut sync_out, &mut h.st, &h.tb, &h.pool, token);
    assert!(sync_out.is_empty(), "unrelated rename must not emit: {}", String::from_utf8_lossy(&sync_out));
    assert_eq!(h.st.generation, gen_before);

    // 3. Index stays fresh: querying for the new unrelated file finds it immediately.
    let found = h.st.search_session.as_mut().unwrap().query(2, "bg_state_2", 10).unwrap();
    assert_eq!(found.total, 1);
    assert_eq!(found.rows[0].0, "cache/bg_state_2.dat");

    // Restore standing query and verify unrelated delete is also suppressed.
    let restored = h.st.search_session.as_mut().unwrap().query(3, "needle_", 20).unwrap();
    let mut tmp = Vec::new();
    super::super::searchreq::emit_session_answer(&mut tmp, &mut h.st, &h.tb, &h.pool, &restored);
    let gen_after_restore = h.st.generation;
    std::fs::remove_file(&f2).unwrap();
    h.wait_structural();
    let del_out = h.drain_worker_delta();
    assert!(del_out.is_empty(), "unrelated delete must not emit: {del_out}");
    assert_eq!(h.st.generation, gen_after_restore);
    h.close();
}

#[test]
fn scroll_after_unrelated_structural_delta_uses_fresh_epoch_pending_rest() {
    let dir = TestDir::new("noop-scroll-pending-rest");
    dir.dir("cache");
    // > FIRST_WINDOW_DEFAULT (350) + head (20) so a first scroll leaves pending_rest non-empty.
    for i in 0..600 {
        dir.file(&format!("needle_{i:03}.txt"), "v");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 20);
    let gen_before = h.st.generation;
    assert_eq!(h.st.listing.len(), 20);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 580);

    // Unrelated create while unscrolled.
    std::fs::write(dir.join("cache/temp_a.bin"), "x").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, gen_before);

    // Scroll partway down (past first window) using refreshed pending_rest.
    assert!(super::super::run::extend_search_listing(&mut h.st, 60));
    let adopted = h.st.listing.len();
    assert!((60..600).contains(&adopted), "adopted={adopted}");

    // Second unrelated create while scrolled partway down must still suppress and keep rest aligned.
    std::fs::write(dir.join("cache/temp_b.bin"), "y").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, gen_before);
    assert_eq!(
        h.st.listing.len() + h.st.search_session.as_ref().unwrap().pending_rest_count(),
        600
    );

    // Scroll to the end: every single one of the 600 matches must appear exactly once.
    assert!(super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 600);
    let mut names: Vec<String> = (0..600).map(|i| h.st.listing.name(i).to_string()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 600, "no duplicate or missing rows after scrolling past suppressed deltas");
    h.close();
}

#[test]
fn matching_changes_and_off_window_matching_rename_still_emit() {
    let dir = TestDir::new("noop-matching-emits");
    for i in 0..100 {
        dir.file(&format!("needle_{i:03}.txt"), "v");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 15);
    let g1 = h.st.generation;

    // Matching create emits.
    std::fs::write(dir.join("needle_999.txt"), "v").unwrap();
    h.wait_structural();
    let out = h.drain_worker_delta();
    assert!(out.contains(r#""n":101"#), "matching create must emit: {out}");
    let g2 = h.st.generation;
    assert!(g2 > g1);

    // Off-window matching rename preserves total=101 and head 0..15, yet MUST emit.
    std::fs::rename(dir.join("needle_090.txt"), dir.join("needle_090_moved.txt")).unwrap();
    h.wait_structural();
    let rename_out = h.drain_worker_delta();
    assert!(
        rename_out.contains(r#""n":101"#),
        "off-window matching rename must still emit: {rename_out}"
    );
    assert!(h.st.generation > g2);
    h.close();
}

#[test]
fn partial_transition_updates_coverage_without_replacing_identical_results() {
    let dir = TestDir::new("noop-partial-emits");
    for i in 0..20 {
        dir.file(&format!("needle_{i:02}.txt"), "v");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 20);
    let g1 = h.st.generation;

    // Inject an inotify overflow event without changing any files.
    let mut ev = [0u8; 16];
    ev[0..4].copy_from_slice(&(-1i32).to_ne_bytes());
    ev[4..8].copy_from_slice(&crate::backend::searchwatch::OVERFLOW.to_ne_bytes());
    h.watch_core().ingest(&ev);
    let out = h.drain_worker_delta();
    assert!(
        out.contains(r#""partial":true"#) && out.contains("watch_overflow"),
        "partial transition must emit even if rows match: {out}"
    );
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.contains(r#""t":"searchcoverage""#), "{out}");
    assert_eq!(h.st.generation, g1);
    h.close();
}

#[test]
fn consecutive_suppressed_deltas_release_remap_and_preserve_later_and_pending_remaps() {
    let dir = TestDir::new("noop-remap-lifecycle");
    dir.dir("cache");
    for i in 0..120 {
        dir.file(&format!("needle_{i:03}.txt"), "v");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 20);
    let g1 = h.st.generation;

    // Two consecutive unrelated deltas must suppress and release their speculative freeze.
    std::fs::write(dir.join("cache/u1.tmp"), "1").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    std::fs::write(dir.join("cache/u2.tmp"), "2").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, g1);

    // Matching delete bumps G1 -> G2 and freezes G1 for searchremap.
    std::fs::remove_file(dir.join("needle_000.txt")).unwrap();
    h.wait_structural();
    let del_out = h.drain_worker_delta();
    assert!(del_out.contains(r#""n":119"#), "{del_out}");
    let g2 = h.st.generation;
    assert!(g2 > g1);

    // Another unrelated delta BEFORE searchremap(from: G1) arrives must suppress AND keep G1's snapshot intact.
    std::fs::write(dir.join("cache/u3.tmp"), "3").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, g2);

    // searchremap(from: G1) maps old row 10 (needle_010.txt) -> row 9 and old row 80 -> row 79.
    let remap = super::super::searchremap::answer(&mut h.st, 1, g1 as usize, &[10, 80], 10);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![9, 79]);
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(9));
    h.close();
}

#[test]
fn open_dir_watch_race_and_displayed_row_touch_behave_accurately() {
    let dir = TestDir::new("noop-opendir-and-touched");
    // A sibling fork can otherwise keep a fixture writer open until after the watch arms.
    for i in 0..80 {
        dir.isolated_file(&format!("needle_{i:03}.txt"), "v1");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 20);
    let g1 = h.st.generation;

    // 1. Unrelated file in scope root patched by say_changed BEFORE SearchDelta is still suppressed.
    std::fs::write(dir.join("root_scratch.tmp"), "x").unwrap();
    let mut changed = Vec::new();
    super::super::run::say_changed(&mut changed, &mut h.st);
    h.wait_structural();
    let out = h.drain_worker_delta();
    assert!(out.is_empty(), "unrelated root file raced by say_changed must still suppress: {out}");
    assert_eq!(h.st.generation, g1);
    assert_eq!(
        h.st.listing.len() + h.st.search_session.as_ref().unwrap().pending_rest_count(),
        80
    );

    // 2. Unrelated create in the SAME burst as a content write to a displayed row MUST still emit.
    std::fs::write(dir.join("root_scratch2.tmp"), "y").unwrap();
    std::fs::write(dir.join("needle_000.txt"), "updated-payload-size").unwrap();
    h.wait_structural();
    let out = h.drain_worker_delta();
    assert!(
        out.contains(r#""s":20"#),
        "displayed row write paired with unrelated create must publish new size: {out}"
    );
    assert!(h.st.generation > g1);
    h.close();
}

#[test]
fn sparse_freeze_and_promoted_meta_refresh_suppress_without_double_counting() {
    let dir = TestDir::new("noop-sparse-and-promoted");
    dir.dir("cache");
    // 10 matching files + 700 non-matching files => 10 < 710 / 64 triggers sparse freeze materialization.
    for i in 0..700 {
        dir.file(&format!("other_{i:03}.dat"), "x");
    }
    for i in 0..10 {
        dir.file(&format!("needle_{i:02}.txt"), "v1");
    }
    let mut h = NoopHarness::open(&dir, "needle_", 4);
    let g1 = h.st.generation;
    assert_eq!(h.st.listing.len(), 4);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 6);

    // Unrelated create triggers sparse freeze (materializing all 10 rows), yet must suppress and zero pending_rest.
    std::fs::write(dir.join("cache/bg.tmp"), "1").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, g1);
    assert_eq!(h.st.listing.len(), 10);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);
    assert_eq!(h.st.window_start(usize::MAX), 10);

    // Meta refresh bumps G1 -> G2 (RestSource::Live), then unrelated create promotes it and suppresses without double-count.
    std::fs::write(dir.join("needle_00.txt"), "v2-updated").unwrap();
    h.watch_core().wait_touched(std::path::Path::new("needle_00.txt"));
    let meta_out = h.drain_worker_delta();
    assert!(meta_out.contains(r#""n":10"#), "{meta_out}");
    let g2 = h.st.generation;
    assert!(g2 > g1);

    std::fs::write(dir.join("cache/bg2.tmp"), "2").unwrap();
    h.wait_structural();
    assert!(h.drain_worker_delta().is_empty());
    assert_eq!(h.st.generation, g2);
    assert_eq!(h.st.window_start(usize::MAX), 10);

    // Remap from G1 still succeeds cleanly.
    let remap = super::super::searchremap::answer(&mut h.st, 1, g1 as usize, &[0, 9], 9);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![0, 9]);
    h.close();
}
