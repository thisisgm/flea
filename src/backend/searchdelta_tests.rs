use super::*;
use crate::backend::events::Event;
use crate::backend::searchjobs::Gate;
use crate::backend::state::{State, Tables};
use crate::backend::testdir::TestDir;
use crate::backend::thumbs::Pool;
use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Harness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl Harness {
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
        // Drain any stale walk wakes before testing deltas.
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

    fn session(&self) -> &Session {
        self.st.search_session.as_ref().unwrap()
    }

    fn wait_touched(&self, rel: &str) {
        self.session()
            .watch
            .as_ref()
            .unwrap()
            .core
            .wait_touched(std::path::Path::new(rel));
    }

    fn wait_structural(&self) {
        self.session().watch.as_ref().unwrap().core.wait_structural();
    }

    fn route(&mut self, event: Event) {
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
    }

    fn drain_one_delta(&mut self) -> bool {
        let token = self.token();
        self.route(Event::SearchDelta(token));
        if self.gate.busy() {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let ev = self
                    .rx
                    .recv_timeout(left)
                    .expect("SearchReady after worker delta");
                if matches!(ev, Event::SearchReady) {
                    self.route(ev);
                    break;
                }
            }
            return true;
        }
        false
    }

    fn take_lines(&mut self) -> Vec<String> {
        String::from_utf8(std::mem::take(&mut self.out))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn close(mut self) {
        self.route(Event::Request(r#"{"c":"searchclose"}"#.into()));
        if let Some(s) = self.st.search_session.take() {
            s.close();
        }
    }
}

#[test]
fn non_matching_content_and_attr_writes_do_not_rerank_or_reanswer() {
    let d = TestDir::new("search-delta-nomatch-writes");
    d.dir("hot");
    let log = d.file("hot/build.log", "0");
    for i in 0..80 {
        d.file(&format!("match_{i:03}.txt"), "a");
    }
    let mut h = Harness::open(&d, "match_", 10);
    assert_eq!(h.session().counters.rankings, 1);
    let epoch_before = h.session().index.lock().unwrap().epoch;
    let rest_before = h.session().pending_rest_len();
    assert_eq!(rest_before, 70);

    for i in 1..=10 {
        std::fs::write(&log, format!("line {i}\n")).unwrap();
        std::fs::set_permissions(
            &log,
            std::fs::Permissions::from_mode(if i % 2 == 0 { 0o644 } else { 0o640 }),
        )
        .unwrap();
        h.wait_touched("hot/build.log");
        h.drain_one_delta();
    }

    assert_eq!(
        h.session().counters.rankings,
        1,
        "content and attribute writes outside the screen must not re-rank"
    );
    assert_eq!(h.session().index.lock().unwrap().epoch, epoch_before);
    assert_eq!(h.session().pending_rest_len(), rest_before);
    assert!(
        h.take_lines().is_empty(),
        "off-screen writes must emit no wire lines"
    );
    h.close();
}

#[test]
fn unchanged_directory_patch_does_not_clear_matches_or_rerank() {
    let d = TestDir::new("search-delta-noop-patch");
    d.dir("hot");
    for i in 0..50 {
        d.file(&format!("hot/match_{i:03}.txt"), "a");
    }
    let mut h = Harness::open(&d, "match_", 10);
    assert_eq!(h.session().counters.rankings, 1);
    let epoch_before = h.session().index.lock().unwrap().epoch;

    // Create and immediately delete a temp file so the directory gets structural events but ends identical.
    let tmp = d.join("hot/tmp.part");
    std::fs::write(&tmp, "x").unwrap();
    std::fs::remove_file(&tmp).unwrap();
    h.wait_structural();
    h.drain_one_delta();

    assert_eq!(
        h.session().counters.rankings,
        1,
        "a no-op directory patch must not re-rank"
    );
    assert_eq!(h.session().index.lock().unwrap().epoch, epoch_before);
    assert_eq!(h.st.listing.len() + h.session().pending_rest_len(), 50);
    assert!(h.take_lines().is_empty());
    h.close();
}

#[test]
fn displayed_row_write_rereads_only_that_row_without_reranking() {
    let d = TestDir::new("search-delta-displayed-write");
    for i in 0..8 {
        d.file(&format!("alpha{i}.txt"), "a");
    }
    let mut h = Harness::open(&d, "alpha", 10);
    assert_eq!(h.session().counters.rankings, 1);
    let misses_before = h.session().row_cache.misses;
    assert_eq!(misses_before, 8);

    let target = d.join("alpha1.txt");
    std::fs::write(&target, "updated-body").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    h.wait_touched("alpha1.txt");
    h.drain_one_delta();

    assert_eq!(
        h.session().counters.rankings,
        1,
        "updating a displayed row must not re-rank the index"
    );
    assert_eq!(
        h.session().row_cache.misses,
        misses_before + 1,
        "only the one changed row may be re-read"
    );
    let lines = h.take_lines();
    assert_eq!(
        lines.len(),
        3,
        "updated row publishes listed/rows/searched: {lines:?}"
    );
    let at = lines[1]
        .find(r#""n":"alpha1.txt""#)
        .expect("alpha1.txt in rows");
    assert_eq!(crate::json::field_usize(&lines[1][at..], "s"), Some(12));
    h.close();
}

#[test]
fn atomic_rename_over_displayed_row_updates_size_without_reranking() {
    let d = TestDir::new("search-delta-atomic-save");
    for i in 0..8 {
        d.file(&format!("alpha{i}.txt"), "a");
    }
    let mut h = Harness::open(&d, "alpha", 10);
    assert_eq!(h.session().counters.rankings, 1);

    let tmp = d.join("tmp-save");
    std::fs::write(&tmp, "atomic-replacement").unwrap();
    std::fs::rename(&tmp, d.join("alpha2.txt")).unwrap();
    h.wait_touched("alpha2.txt");
    h.drain_one_delta();

    assert_eq!(
        h.session().counters.rankings,
        1,
        "atomic save over existing displayed file must not re-rank"
    );
    let lines = h.take_lines();
    assert_eq!(
        lines.len(),
        3,
        "atomic save publishes refreshed size: {lines:?}"
    );
    let at = lines[1]
        .find(r#""n":"alpha2.txt""#)
        .expect("alpha2.txt in rows");
    assert_eq!(crate::json::field_usize(&lines[1][at..], "s"), Some(18));
    h.close();
}

#[test]
fn a_file_come_and_gone_moves_the_displayed_folders_date_without_reranking() {
    let d = TestDir::new("search-delta-folder-date");
    let folder = d.dir("alphadir");
    let old = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    std::fs::File::open(&folder).unwrap().set_modified(old).unwrap();
    let mut h = Harness::open(&d, "alpha", 10);

    std::fs::write(folder.join("gone"), "x").unwrap();
    std::fs::remove_file(folder.join("gone")).unwrap();
    h.wait_touched("alphadir");
    h.drain_one_delta();

    assert_eq!(h.session().counters.rankings, 1, "no name is left changed");
    let lines = h.take_lines();
    let rows = lines.iter().find(|line| line.contains(r#""t":"rows""#)).expect("rows");
    let shown = crate::json::field_usize(rows, "m").expect("date");
    assert!(shown > 1_000_000_000, "the folder's row keeps its old date: {rows}");
    h.close();
}

#[test]
fn burst_of_real_name_changes_is_coalesced_and_delivers_last_change() {
    let d = TestDir::new("search-delta-burst");
    d.dir("sub");
    let mut h = Harness::open(&d, "burst_", 100);
    let token = h.token();

    // Emit 20 real creates spaced across 300 ms; pump must coalesce them rather than sending one wake per file.
    for i in 0..20 {
        d.file(&format!("sub/burst_{i:02}.txt"), "x");
        std::thread::sleep(Duration::from_millis(15));
    }
    let mut wakes = 0usize;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if h.st.listing.len() == 20 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "burst must settle with all 20 files, got {}",
            h.st.listing.len()
        );
        match h.rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::SearchDelta(t)) if t == token => {
                wakes += 1;
                h.drain_one_delta();
            }
            Ok(_) | Err(_) => {}
        }
    }
    assert!(
        wakes <= 3,
        "20 burst creates must coalesce to at most 3 delta wakes, got {wakes}"
    );
    assert!(
        h.session().counters.rankings <= 4,
        "20 burst creates must not re-rank per file, got {}",
        h.session().counters.rankings
    );
    h.close();
}

#[test]
fn displayed_row_refresh_preserves_searchremap_and_select_all() {
    let d = TestDir::new("search-delta-remap");
    for i in 0..20 {
        d.file(&format!("alpha{i:02}.txt"), "a");
    }
    let mut h = Harness::open(&d, "alpha", 5);
    let stamp_before = h.st.generation as usize;

    std::fs::write(d.join("alpha00.txt"), "longer").unwrap();
    h.wait_touched("alpha00.txt");
    h.drain_one_delta();

    let lines = h.take_lines();
    assert_eq!(lines.len(), 3);
    let remap = super::super::searchremap::answer(&mut h.st, 1, stamp_before, &[0, 12], 12);
    assert!(
        crate::json::field_bool(&remap, "ok"),
        "searchremap must succeed after refresh: {remap}"
    );
    let doc = crate::jsondoc::parse(&remap).expect("valid searchremap json");
    let rows: Vec<usize> = doc
        .get("rows")
        .and_then(crate::jsondoc::Json::as_array)
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as usize)
        .collect();
    assert_eq!(rows, [0, 12], "{remap}");
    assert_eq!(
        doc.get("cursor").and_then(crate::jsondoc::Json::as_f64),
        Some(12.0),
        "{remap}"
    );
    // Select all still sees every match.
    super::super::run::extend_search_listing(&mut h.st, usize::MAX);
    assert_eq!(h.st.listing.len(), 20);
    h.close();
}
