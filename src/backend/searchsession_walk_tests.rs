use super::*;
use crate::backend::searchwalkhold::wait_walk_landed;
use std::time::Duration;

#[test]
fn close_frees_the_arena_to_zero_bytes() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let s = Session::open_sync(&root, &root, false);
    let bytes = s.index_bytes();
    let indexed = s.indexed();
    assert!(
        bytes > 0,
        "the arena holds {} bytes over {} rows",
        bytes,
        indexed
    );
    eprintln!(
        "session index: {} bytes over {} rows, {} bytes per entry",
        bytes,
        indexed,
        bytes / indexed
    );
    let arena = Arc::downgrade(&s.index);
    s.close();
    assert!(
        arena.upgrade().is_none(),
        "no owner holds the arena after close"
    );
}

#[test]
fn a_query_while_walking_re_runs_with_its_own_gen_at_landing() {
    let d = TestDir::new("landingwalk");
    for i in 0..10 {
        d.dir(&format!("d{}", i));
    }
    let root = d.path().to_str().expect("utf-8").to_string();
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    // Park the walk at its first directory, so the query below answers from a partial index.
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(1);
    let mut s =
        Session::open_async_with_probes(&root, &root, false, walked_tx, Arc::clone(&probes));
    parked
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the walk parks at its first directory");
    let partial = s
        .query(1, "zzz-nomatch", 100)
        .expect("gen 1 answers while walking");
    assert!(
        partial.walking,
        "the answer says walking over {} indexed rows",
        partial.indexed
    );
    assert_eq!(partial.total, 0, "no match yet over the partial index");
    let _ = release.send(());
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), |_| false);
    assert!(s.poll_walked(), "the landing announces once");
    assert!(!s.poll_walked(), "the landing never announces twice");
    let landed = s
        .re_answer_standing()
        .expect("the standing query re-runs at landing");
    assert_eq!(
        landed.r#gen, 1,
        "the landing carries the standing query's own gen"
    );
    assert!(!landed.walking, "the landing says walking false");
    assert!(landed.ms > 0.0, "the landing carries the walk's ms");
    assert!(s.landing().is_none(), "no second landing re-run");
}

#[test]
fn close_mid_walk_opens_no_directory_after_close() {
    let d = TestDir::new("cancelwalk");
    for i in 0..20 {
        d.dir(&format!("d{}", i));
    }
    let root = d.path().to_str().expect("utf-8").to_string();
    // Single-threaded remote-shaped walk, so the hold lands deterministically mid-walk.
    let body = crate::backend::mountinfo::read_body();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(3);
    let scope = PathBuf::from(&root);
    let thread_probes = Arc::clone(&probes);
    let worker = std::thread::spawn(move || {
        crate::backend::searchwalk::walk(&scope, false, true, &body, &thread_probes)
    });
    parked
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the walk parks after 3 opens");
    // Close lands mid-walk: the flag goes up while the walker is parked.
    probes.cancel.store(true, Ordering::Relaxed);
    let opened_at_close = probes.opened.load(Ordering::Relaxed);
    let _ = release.send(());
    worker.join().expect("the walk ends after release");
    assert_eq!(
        probes.opened.load(Ordering::Relaxed),
        opened_at_close,
        "0 directories open after close over {} opened",
        opened_at_close
    );
}

#[test]
fn a_remote_shaped_scope_walks_through_the_bound() {
    crate::backend::iomount::test_reset();
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let body = crate::backend::mountinfo::read_body();
    let probes = Arc::new(WalkProbes::new());
    let scope = PathBuf::from(&root);
    let (index, dirs) = crate::backend::searchwalk::walk(&scope, false, true, &body, &probes);
    assert_eq!(dirs, 4, "4 directories walked over the fixture");
    assert!(
        index.len() >= 6,
        "the remote walk indexes {} rows",
        index.len()
    );
    assert!(
        crate::backend::iomount::test_calls() > 0,
        "the remote walk takes the bound"
    );
}

#[test]
fn an_update_push_is_due_only_past_the_batch_window() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    let _ = s.query(1, "bench", 100).expect("the first query answers");
    assert!(!s.batch_due(), "no update push right after an answer");
    s.test_set_last_batch(Instant::now() - std::time::Duration::from_millis(BATCH_MS));
    assert!(s.batch_due(), "an update push is due past the batch window");
}

#[test]
fn cancel_walk_keeps_the_session_and_its_partial_index() {
    let d = TestDir::new("cancelwalk");
    for i in 0..10 {
        d.dir(&format!("d{}", i));
    }
    d.file("bench.txt", "");
    let root = d.path().to_str().expect("utf-8").to_string();
    let (walked_tx, _walked_rx) = crate::backend::events::channel();
    // Park the walk at its first directory, so the cancel below lands mid-walk.
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(1);
    let mut s =
        Session::open_async_with_probes(&root, &root, false, walked_tx, Arc::clone(&probes));
    parked
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the walk parks at its first directory");
    let partial = s
        .query(1, "bench", 100)
        .expect("gen 1 answers while walking");
    assert!(
        partial.walking,
        "the answer says walking over {} indexed rows",
        partial.indexed
    );
    let cancelled = s.cancel_walk().expect("a running walk cancels");
    assert_eq!(
        cancelled.r#gen, 1,
        "the cancel keeps the standing query's gen"
    );
    let answer = cancelled.answer.expect("a standing query re-answers");
    assert_eq!(answer.r#gen, 1, "the re-answer carries its own gen");
    assert!(!answer.walking, "the re-answer says walking false");
    assert_eq!(
        cancelled.indexed,
        s.indexed(),
        "the kept index size is reported"
    );
    // The landing event still arrives; the cancel swallowed it, so nothing re-runs.
    let _ = release.send(());
    assert!(s.landing().is_none(), "no landing re-run after a cancel");
    let kept = s
        .query(2, "bench", 100)
        .expect("a later query answers from the kept index");
    assert_eq!(kept.total, answer.total, "the kept index answers alike");
    assert_eq!(
        s.counters.walks_started, 1,
        "still 1 walk after cancel and query"
    );
}

#[test]
fn cancel_walk_with_no_walk_running_answers_nothing() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    assert!(
        s.cancel_walk().is_none(),
        "a landed walk has nothing to stop"
    );
    let _ = s.query(1, "bench", 100).expect("gen 1 answers");
    assert!(
        s.cancel_walk().is_none(),
        "still nothing to stop after landing"
    );
}

#[test]
fn an_empty_standing_query_lands_one_searched_line() {
    let d = TestDir::new("landingempty");
    for i in 0..6 {
        d.dir(&format!("d{}", i));
    }
    let root = d.path().to_str().expect("utf-8").to_string();
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(1);
    let mut s =
        Session::open_async_with_probes(&root, &root, false, walked_tx, Arc::clone(&probes));
    parked
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the walk parks");
    s.note_folder_count(7);
    s.claim_gen(1, "", 100);
    let _ = release.send(());
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), |_| false);
    assert!(s.poll_walked(), "the landing announces once");
    let (r#gen, n, scanned, _) = s.landing_empty().expect("the empty query lands one line");
    assert_eq!(
        (r#gen, n, scanned),
        (1, 7, 7),
        "the standing gen with the remembered folder count"
    );
    assert!(s.landing_empty().is_none(), "no second landing line");
}
