// Regression tests for the race where the open-folder watcher patches before the recursive watcher fires.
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

struct OpenDirHarness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl OpenDirHarness {
    fn open(root: &TestDir, query: &str) -> Self {
        let (events, rx) = crate::backend::events::channel();
        let scope = root.path().to_str().unwrap();
        let mut session = Session::open_async(scope, scope, false, events.clone());
        session.join_walk();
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
        let answer = session.query(1, query, 50).unwrap();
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

    fn open_folder_watch_first(&mut self) {
        let session = self.st.search_session.as_mut().unwrap();
        let folder = session.folder.clone();
        session.row_cache.clear();
        assert!(session.patch_open_dir(&folder));
    }

    fn recursive_watch_second(&mut self) {
        let token = self.st.search_session.as_ref().unwrap().watch_token();
        self.st
            .search_session
            .as_ref()
            .unwrap()
            .watch
            .as_ref()
            .unwrap()
            .core
            .flush();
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
        if self.gate.busy() {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let ev = self
                    .rx
                    .recv_timeout(left)
                    .expect("SearchReady after worker delta");
                if matches!(ev, Event::SearchReady) {
                    let _ = self.gate.route(
                        ev,
                        &mut self.st,
                        &mut self.out,
                        &self.tb,
                        &self.pool,
                        &self.events,
                        &mut self.buffered,
                        false,
                    );
                    break;
                }
            }
        }
    }

    fn take_output(&mut self) -> String {
        String::from_utf8(std::mem::take(&mut self.out)).unwrap()
    }

    fn listing_names(&self) -> Vec<String> {
        (0..self.st.listing.len())
            .map(|row| self.st.listing.name(row).to_string())
            .collect()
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
fn open_folder_watch_before_recursive_watch_answers_create_remove_and_rename() {
    let d = TestDir::new("search-opendir-first-file");
    d.file("needle-one.txt", "a");
    let mut h = OpenDirHarness::open(&d, "needle");
    assert_eq!(h.listing_names(), vec!["needle-one.txt"]);

    // Create directly in searched folder, open-folder watcher runs first.
    d.file("needle-two.txt", "b");
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.contains("needle-two.txt"), "create answer missing: {out}");
    assert_eq!(h.listing_names().len(), 2);

    // Rename directly in searched folder, open-folder watcher runs first.
    std::fs::rename(d.join("needle-two.txt"), d.join("needle-renamed.txt")).unwrap();
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.contains("needle-renamed.txt"), "rename answer missing: {out}");
    assert!(!h.listing_names().iter().any(|n| n == "needle-two.txt"));

    // Remove directly in searched folder, open-folder watcher runs first.
    std::fs::remove_file(d.join("needle-renamed.txt")).unwrap();
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.contains(r#""t":"searched""#), "remove answer missing: {out}");
    assert_eq!(h.listing_names(), vec!["needle-one.txt"]);

    h.close();
}

#[test]
fn open_folder_watch_before_recursive_watch_answers_folder_removal_and_move_out() {
    let d = TestDir::new("search-opendir-first-dir");
    let outside = TestDir::new("search-opendir-outside");
    d.file("needle-keep.txt", "k");
    d.dir("gone-dir");
    d.dir("moved-dir");
    d.file("gone-dir/needle-child.txt", "c");
    d.file("moved-dir/needle-moved.txt", "m");
    let mut h = OpenDirHarness::open(&d, "needle");
    assert_eq!(h.listing_names().len(), 3);

    // Folder removed directly under searched folder, open-folder watcher runs first.
    std::fs::remove_dir_all(d.join("gone-dir")).unwrap();
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.contains(r#""t":"searched""#), "folder removal answer missing: {out}");
    assert!(
        !h.listing_names().iter().any(|n| n.contains("gone-dir")),
        "deleted folder remained in results: {:?}",
        h.listing_names()
    );

    // Folder moved outside searched folder, open-folder watcher runs first.
    std::fs::rename(d.join("moved-dir"), outside.join("moved-dir")).unwrap();
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.contains(r#""t":"searched""#), "folder move-out answer missing: {out}");
    assert_eq!(h.listing_names(), vec!["needle-keep.txt"]);

    h.close();
}

#[test]
fn open_folder_watch_on_content_write_keeps_write_storm_fast_path() {
    let d = TestDir::new("search-opendir-content-only");
    d.file("needle-keep.txt", "k");
    d.file("other.log", "0");
    let mut h = OpenDirHarness::open(&d, "needle");
    let rankings_before = h.st.search_session.as_ref().unwrap().counters.rankings;

    std::fs::write(d.join("other.log"), "updated content").unwrap();
    h.open_folder_watch_first();
    h.recursive_watch_second();
    let out = h.take_output();
    assert!(out.is_empty(), "off-screen content write must not answer: {out}");
    assert_eq!(
        h.st.search_session.as_ref().unwrap().counters.rankings,
        rankings_before,
        "content-only write must not re-rank"
    );
    h.close();
}
