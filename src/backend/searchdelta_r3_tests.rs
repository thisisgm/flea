// Round-3 regressions: epoch+generation guards in unfreeze_if_current, Owned/Promoted safety, and remap fidelity.
use super::*;
use crate::backend::events::Event;
use crate::backend::searchjobs::Gate;
use crate::backend::state::{State, Tables};
use crate::backend::testdir::TestDir;
use crate::backend::thumbs::Pool;
use flea::bytename::ExactText as _;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct R3Harness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl R3Harness {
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

    fn wait_touched(&self, rel: &str) {
        self.watch_core().wait_touched(std::path::Path::new(rel));
    }

    fn wait_structural(&self) {
        self.watch_core().wait_structural();
    }

    fn route_and_drain(&mut self, event: Event) -> String {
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
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.gate.busy() {
            let rem = deadline.saturating_duration_since(Instant::now());
            let next = self
                .rx
                .recv_timeout(rem)
                .expect("search job worker did not finish in time");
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
}

#[test]
fn r3_delete_two_then_meta_append_extends_all_498_without_panic() {
    let dir = TestDir::new("r3-delete-two-meta-498");
    for i in 0..500 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R3Harness::open(&dir, "needle", 50);
    let token = h.token();
    assert_eq!(h.st.listing.len(), 50);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 450);

    // Delete 2 files so index compacts E1 -> E2 (len 500 -> 498).
    std::fs::remove_file(dir.join("needle-000.txt")).unwrap();
    std::fs::remove_file(dir.join("needle-001.txt")).unwrap();
    let mut changed = Vec::new();
    super::super::run::say_changed(&mut changed, &mut h.st);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    // Metadata-only append before SearchDelta leaves index at E2 == E2; say_changed must not restore stale E1 rows.
    std::fs::write(dir.join("needle-002.txt"), "v2-appended-before-delta").unwrap();
    super::super::run::say_changed(&mut changed, &mut h.st);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    // Structural delta publishes the 498-row answer, then a second metadata-only append runs both watchers.
    h.wait_structural();
    let delta_out = h.route_and_drain(Event::SearchDelta(token));
    assert!(delta_out.contains(r#""n":498"#), "expected 498 rows: {delta_out}");

    std::fs::write(dir.join("needle-002.txt"), "v3-appended-after-delta").unwrap();
    super::super::run::say_changed(&mut changed, &mut h.st);
    h.wait_touched("needle-002.txt");
    let mut meta_out = Vec::new();
    assert!(try_meta_delta(&mut meta_out, &mut h.st, &h.tb, &h.pool, token));
    let meta_text = String::from_utf8(meta_out).unwrap();
    assert!(meta_text.contains(r#""n":498"#), "meta refresh must keep 498: {meta_text}");

    // Extend for window past row 50 and full extend must not OOB-panic and must reach exact 498 rows.
    assert!(super::super::run::extend_search_listing(&mut h.st, 100));
    let mut win_out = Vec::new();
    super::super::run::write_window_gen(&mut win_out, &mut h.st, 50, 50, &h.tb, Some(1));
    let win_text = String::from_utf8(win_out).unwrap();
    assert!(win_text.contains("needle-052.txt"), "window past 50 must include row 50: {win_text}");
    assert!(super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 498);
}

#[test]
fn r3_meta_refresh_then_shrink_below_window_then_unchanged_never_injects_stale_ids() {
    let dir = TestDir::new("r3-meta-shrink-unchanged");
    for i in 0..120 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R3Harness::open(&dir, "needle", 20);
    let token = h.token();
    let g1 = h.st.generation as usize;

    // 1. Metadata refresh (G1 -> G2) sets RestSource::Live.
    std::fs::write(dir.join("needle-000.txt"), "v2-meta").unwrap();
    h.wait_touched("needle-000.txt");
    let mut out = Vec::new();
    assert!(try_meta_delta(&mut out, &mut h.st, &h.tb, &h.pool, token));
    assert!(h.st.generation as usize > g1);

    // 2. Structural delete shrinks matches from 120 to 10: first say_changed promotes Live -> Promoted (E1 -> E2, still G2),
    //    then a second unchanged say_changed (E2 == E2, still G2) must NOT demote Promoted or inject stale E1 rows.
    for i in 10..120 {
        std::fs::remove_file(dir.join(&format!("needle-{i:03}.txt"))).unwrap();
    }
    let mut pre_changed = Vec::new();
    super::super::run::say_changed(&mut pre_changed, &mut h.st);
    super::super::run::say_changed(&mut pre_changed, &mut h.st);
    assert_eq!(
        h.st.search_session.as_ref().unwrap().pending_rest_count(),
        0,
        "unchanged say_changed at same G2 after E1->E2 must not inject stale E1 rows from Promoted"
    );
    h.wait_structural();
    let del_out = h.route_and_drain(Event::SearchDelta(token));
    assert!(del_out.contains(r#""n":10"#), "expected 10 remaining: {del_out}");
    assert_eq!(h.st.listing.len(), 10);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    // 3. Unchanged events (say_changed, try_meta_delta, temp churn) before searchremap(from: G1).
    let mut changed = Vec::new();
    super::super::run::say_changed(&mut changed, &mut h.st);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    std::fs::write(dir.join("needle-000.txt"), "v3-meta-after-delete").unwrap();
    h.wait_touched("needle-000.txt");
    let mut meta2 = Vec::new();
    assert!(try_meta_delta(&mut meta2, &mut h.st, &h.tb, &h.pool, token));
    let meta2_text = String::from_utf8(meta2).unwrap();
    assert!(meta2_text.contains(r#""n":10"#), "refresh after shrink must stay n=10: {meta2_text}");
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    let tmp = dir.join("scratch.tmp");
    std::fs::write(&tmp, "x").unwrap();
    std::fs::remove_file(&tmp).unwrap();
    h.wait_structural();
    let _ = h.route_and_drain(Event::SearchDelta(token));
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

    // 4. Extend stays at 10 without panic, and searchremap from G1 maps row 5 accurately.
    assert!(!super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 10);
    let remap = super::super::searchremap::answer(&mut h.st, 1, g1, &[5, 110], 5);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![5]);
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(5));
}

fn assert_meta_delete_meta_remaps_needle_010(via_say_changed: bool) {
    let tag = if via_say_changed { "r3-remap-say-changed" } else { "r3-remap-try-meta" };
    let dir = TestDir::new(tag);
    for i in 0..120 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R3Harness::open(&dir, "needle", 20);
    let token = h.token();
    let g1 = h.st.generation as usize;
    assert!(
        h.st.listing.path(&h.st.base, 10).exact_text().ends_with("needle-010.txt"),
        "row 10 at G1 must be needle-010.txt"
    );

    // 1. Metadata write (G1 -> G2, RestSource::Live).
    std::fs::write(dir.join("needle-001.txt"), "v2-meta").unwrap();
    h.wait_touched("needle-001.txt");
    let mut out = Vec::new();
    assert!(try_meta_delta(&mut out, &mut h.st, &h.tb, &h.pool, token));

    // 2. Delete needle-000.txt (E1 -> E2, G2 -> G3, pending_rest = Some(99 rows)).
    std::fs::remove_file(dir.join("needle-000.txt")).unwrap();
    h.wait_structural();
    let del_out = h.route_and_drain(Event::SearchDelta(token));
    assert!(del_out.contains(r#""n":119"#), "{del_out}");
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 99);

    // 3. Unchanged event (E2 == E2) must NOT demote Promoted back to Live.
    std::fs::write(dir.join("needle-001.txt"), "v3-meta-second").unwrap();
    if via_say_changed {
        let mut changed = Vec::new();
        super::super::run::say_changed(&mut changed, &mut h.st);
    } else {
        h.wait_touched("needle-001.txt");
        let mut out2 = Vec::new();
        assert!(try_meta_delta(&mut out2, &mut h.st, &h.tb, &h.pool, token));
    }

    // 4. searchremap(from: G1) for row 10 (needle-010.txt) must land on row 9, NOT row 10 (needle-011.txt).
    let remap = super::super::searchremap::answer(&mut h.st, 1, g1, &[10], 10);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![9]);
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(9));
    assert!(
        h.st.listing.path(&h.st.base, 9).exact_text().ends_with("needle-010.txt"),
        "remapped row 9 must be needle-010.txt"
    );
}

#[test]
fn r3_meta_refresh_delete_first_then_unchanged_remaps_same_file_both_watchers() {
    assert_meta_delete_meta_remaps_needle_010(true);
    assert_meta_delete_meta_remaps_needle_010(false);
}

#[test]
fn r3_promoted_generation_bump_same_epoch_does_not_demote_to_live() {
    let dir = TestDir::new("r3-promoted-gen-same-epoch");
    for i in 0..120 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R3Harness::open(&dir, "needle", 20);
    let token = h.token();
    let g1 = h.st.generation as usize;

    // 1. Metadata write bumps G1 -> G2 (RestSource::Live).
    std::fs::write(dir.join("needle-000.txt"), "v2-meta").unwrap();
    h.wait_touched("needle-000.txt");
    let mut out = Vec::new();
    assert!(try_meta_delta(&mut out, &mut h.st, &h.tb, &h.pool, token));
    let epoch_before = super::super::searchremap::session_epoch(&h.st);

    // 2. Speculative freeze promotes Live -> Promoted { stamp: G2, epoch: E1 }.
    super::super::searchremap::freeze(&mut h.st);

    // 3. Emit a re-ordered answer at G3 WITHOUT advancing index.epoch (simulating tag re-rank / answer_debt).
    let mut reordered = h.st.search_session.as_mut().unwrap().re_answer_now().unwrap();
    reordered.rows.reverse();
    let mut emit_out = Vec::new();
    super::super::searchreq::emit_session_answer(&mut emit_out, &mut h.st, &h.tb, &h.pool, &reordered);
    assert_eq!(super::super::searchremap::session_epoch(&h.st), epoch_before, "epoch stayed unchanged");

    // 4. unfreeze_if_current sees same epoch E1 but newer generation G3 != G2, so it must NOT demote to Live.
    super::super::searchremap::unfreeze_if_current(&mut h.st);

    // 5. Remap row 0 (needle-000.txt in G1) must map to row 19 (reversed order in G3), NOT stay at row 0.
    let remap = super::super::searchremap::answer(&mut h.st, 1, g1, &[0], 0);
    assert!(crate::json::field_bool(&remap, "ok"), "{remap}");
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![19]);
    assert_eq!(crate::json::field_usize(&remap, "cursor"), Some(19));
}

#[test]
fn r3_owned_structural_mutation_same_gen_then_unchanged_never_injects_stale_rows() {
    for via_writes in [false, true] {
        let tag = if via_writes { "r3-owned-writes-stale" } else { "r3-owned-say-changed-stale" };
        let dir = TestDir::new(tag);
        for i in 0..120 {
            dir.file(&format!("needle-{i:03}.txt"), "v1");
        }
        let mut h = R3Harness::open(&dir, "needle", 20);
        let token = h.token();
        let g1 = h.st.generation;
        assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 100);

        // 1. Delete 110 files and mutate index E1 -> E2 while st.generation stays at G1 (RestSource::Owned).
        let mut deleted = Vec::new();
        for i in 10..120 {
            let p = dir.join(&format!("needle-{i:03}.txt"));
            std::fs::remove_file(&p).unwrap();
            deleted.push(p);
        }
        let mut changed = Vec::new();
        if via_writes {
            super::super::run::patch_session_paths(&mut h.st, deleted);
        } else {
            super::super::run::say_changed(&mut changed, &mut h.st);
        }
        assert_eq!(h.st.generation, g1, "generation has not bumped yet");
        assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 0);

        // 2. Second unchanged say_changed and unchanged patch_session_paths see E2 == E2, same G1.
        //    unfreeze_if_current must NOT restore stale E1 rows into session.pending_rest.
        super::super::run::say_changed(&mut changed, &mut h.st);
        super::super::run::patch_session_paths(&mut h.st, vec![dir.join("needle-000.txt")]);
        assert_eq!(
            h.st.search_session.as_ref().unwrap().pending_rest_count(),
            0,
            "stale E1 rows must never be injected into E2 pending_rest"
        );

        // 3. After structural delta lands G2 with 10 rows, extending must not panic and keeps 10 rows.
        h.wait_structural();
        let del_out = h.route_and_drain(Event::SearchDelta(token));
        assert!(del_out.contains(r#""n":10"#), "{del_out}");
        assert!(!super::super::run::extend_search_listing(&mut h.st, usize::MAX));
        assert_eq!(h.st.listing.len(), 10);
    }
}
