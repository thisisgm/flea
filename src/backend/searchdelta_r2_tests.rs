// Round-2 regressions: promoted remap unfreeze, sync on_delta unfreeze, walk-end size eviction, .hidden folder mtime.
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

struct R2Harness {
    st: State,
    tb: Tables,
    pool: Pool,
    gate: Gate,
    events: crate::backend::events::Sender<Event>,
    rx: Receiver<Event>,
    buffered: VecDeque<Event>,
    out: Vec<u8>,
}

impl R2Harness {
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
}

#[test]
fn meta_refresh_then_temp_churn_and_atomic_save_preserve_pending_rest_and_remap() {
    let dir = TestDir::new("r2-promoted-unfreeze");
    for i in 0..120 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R2Harness::open(&dir, "needle", 20);
    let token = h.token();
    let stamp1 = h.st.generation as usize;
    assert_eq!(h.st.listing.len(), 20);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 100);

    // 1. Metadata write to displayed file bumps stamp to G2 and sets RestSource::Live.
    std::fs::write(dir.join("needle-000.txt"), "v2-meta-write").unwrap();
    h.wait_touched("needle-000.txt");
    let meta_out = h.route_and_drain(Event::SearchDelta(token));
    assert!(meta_out.contains(r#""n":120"#), "{meta_out}");
    assert!(h.st.generation as usize > stamp1);

    // 2. Temp file create + delete produces a structural delta reconciling to DeltaOutcome::None.
    let tmp = dir.join("scratch-temp.tmp");
    std::fs::write(&tmp, "transient").unwrap();
    std::fs::remove_file(&tmp).unwrap();
    h.wait_structural();
    let _ = h.route_and_drain(Event::SearchDelta(token));
    assert_eq!(
        h.st.search_session.as_ref().unwrap().pending_rest_count(),
        100,
        "DeltaOutcome::None after meta refresh must demote promoted snapshot and keep pending_rest"
    );

    // 3. Atomic save (write temp + rename over displayed file) reconciles to DeltaOutcome::Meta.
    let stage = dir.join("atomic-stage.tmp");
    std::fs::write(&stage, "v3-atomic-save-payload").unwrap();
    std::fs::rename(&stage, dir.join("needle-000.txt")).unwrap();
    h.wait_touched("needle-000.txt");
    let atomic_out = h.route_and_drain(Event::SearchDelta(token));
    assert!(
        atomic_out.contains(r#""n":120"#),
        "atomic save after meta refresh must report n=120, not truncate to 20: {atomic_out}"
    );
    assert_eq!(
        h.st.search_session.as_ref().unwrap().pending_rest_count(),
        100,
        "pending_rest must survive atomic save after meta refresh"
    );

    // 4. Paging reaches all 120 rows, and searchremap from stamp1 still succeeds.
    assert!(super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 120);
    let remap = super::super::searchremap::answer(&mut h.st, 1, stamp1, &[0, 110], 110);
    assert!(
        crate::json::field_bool(&remap, "ok"),
        "remap from G1 must still succeed: {remap}"
    );
    assert_eq!(crate::json::field_usize_array(&remap, "rows"), vec![0, 110]);
}

#[test]
fn sync_on_delta_atomic_save_preserves_pending_rest_and_total() {
    let dir = TestDir::new("r2-sync-ondelta-atomic");
    for i in 0..120 {
        dir.file(&format!("needle-{i:03}.txt"), "v1");
    }
    let mut h = R2Harness::open(&dir, "needle", 20);
    let token = h.token();
    assert_eq!(h.st.listing.len(), 20);
    assert_eq!(h.st.search_session.as_ref().unwrap().pending_rest_count(), 100);

    // First, temp file create + delete (DeltaOutcome::None) via synchronous on_delta().
    let tmp = dir.join("transient.tmp");
    std::fs::write(&tmp, "gone").unwrap();
    std::fs::remove_file(&tmp).unwrap();
    h.wait_structural();
    let mut none_out = Vec::new();
    on_delta(&mut none_out, &mut h.st, &h.tb, &h.pool, token);
    assert_eq!(
        h.st.search_session.as_ref().unwrap().pending_rest_count(),
        100,
        "sync on_delta must unfreeze pending_rest on DeltaOutcome::None"
    );

    // Then, atomic save over displayed file (DeltaOutcome::Meta) via synchronous on_delta().
    let stage = dir.join("stage.tmp");
    std::fs::write(&stage, "v2-atomic-sync").unwrap();
    std::fs::rename(&stage, dir.join("needle-000.txt")).unwrap();
    h.wait_touched("needle-000.txt");

    let mut out = Vec::new();
    on_delta(&mut out, &mut h.st, &h.tb, &h.pool, token);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains(r#""n":120"#),
        "sync on_delta atomic save must keep n=120: {text}"
    );
    assert_eq!(
        h.st.search_session.as_ref().unwrap().pending_rest_count(),
        100,
        "sync on_delta must unfreeze pending_rest on DeltaOutcome::Meta"
    );
    assert!(super::super::run::extend_search_listing(&mut h.st, usize::MAX));
    assert_eq!(h.st.listing.len(), 120);
}

#[test]
fn apply_watch_deltas_evicts_cached_folder_size_on_child_metadata_write() {
    let dir = TestDir::new("r2-walk-end-size-evict");
    dir.dir("target_dir");
    let child = dir.file("target_dir/child.txt", "1234");
    let mut h = R2Harness::open(&dir, "target_dir", 10);
    {
        let session = h.st.search_session.as_mut().unwrap();
        session.wish_sizes(Some(10));
        session.sizes.unhurried();
    }
    super::super::answersizes::fill(&mut h.st, 0, 10);
    let before = h
        .st
        .dirsizes
        .get(&0)
        .copied()
        .map(|s| s.size().bytes)
        .expect("initial folder size must be cached");

    // Child metadata-only write (+16 bytes, no name change), followed by walk-completion apply_watch_deltas().
    std::fs::write(&child, "1234567890abcdefghij").unwrap();
    h.wait_touched("target_dir/child.txt");
    let structural = h.st.search_session.as_mut().unwrap().apply_watch_deltas();
    assert!(!structural, "child content write is metadata-only, not structural");

    // Final answer refills dirsizes from session.sizes; eviction forces a fresh walk returning before + 16.
    h.st.dirsizes.clear();
    super::super::answersizes::fill(&mut h.st, 0, 10);
    assert_eq!(
        h.st.dirsizes.get(&0).copied().map(|s| s.size().bytes),
        Some(before + 16),
        "apply_watch_deltas must evict ancestor folder sizes before discarding Meta"
    );
}

#[test]
fn dot_hidden_without_hiding_entries_refreshes_displayed_folder_mtime() {
    let dir = TestDir::new("r2-dot-hidden-mtime");
    let folder = dir.dir("folder_target");
    dir.file("folder_target/visible.txt", "keep");
    // Backdate folder mtime so creating .hidden produces a strictly newer second-level mtime.
    let old = std::time::SystemTime::now() - Duration::from_secs(10);
    let _ = filetime_set(&folder, old);

    let mut h = R2Harness::open(&dir, "folder_target", 10);
    let token = h.token();
    let old_mtime = std::fs::metadata(&folder)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    // Create a .hidden file naming a non-existent file: visible entries stay unchanged, but folder mtime advances.
    std::fs::write(folder.join(".hidden"), "does-not-exist\n").unwrap();
    let new_mtime = std::fs::metadata(&folder)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert!(new_mtime > old_mtime, "folder mtime must advance on .hidden creation");

    h.wait_touched("folder_target");
    let reply = h.route_and_drain(Event::SearchDelta(token));
    assert!(
        reply.contains(r#""t":"rows""#) && reply.contains(&format!(r#""m":{new_mtime}"#)),
        "creating .hidden that hides nothing must still refresh displayed folder mtime: {reply}"
    );
}

fn filetime_set(path: &std::path::Path, at: std::time::SystemTime) -> std::io::Result<()> {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as libc::time_t;
    let times = [
        libc::timespec { tv_sec: secs, tv_nsec: 0 },
        libc::timespec { tv_sec: secs, tv_nsec: 0 },
    ];
    let cpath = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()))
        .unwrap();
    let rc = unsafe { libc::utimensat(libc::AT_FDCWD, cpath.as_ptr(), times.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
