use super::super::*;
use crate::backend::testdir::TestDir;

fn compared(session: &mut Session, full: &mut Session, query: &str) -> (usize, bool, usize) {
    full.clear_matches();
    let gen = session.last_answered_gen + 1;
    let actual = session.query(gen, query, 0).unwrap();
    let expected = full.query(gen, query, 0).unwrap();
    assert_eq!(actual.typos, expected.typos, "{query}: typo pass");
    assert_eq!(actual.total, expected.total, "{query}: total");
    assert_eq!(actual.indexed, expected.indexed, "{query}: indexed");
    assert_eq!(session.last_matches, full.last_matches, "{query}: row IDs");
    // With a zero-size head, every visible score remains in the rest.
    for current in [&mut *session, &mut *full] {
        if let Some(rest) = &mut current.pending_rest {
            let index = current.index.lock().unwrap();
            rest.promote(usize::MAX, &index, &mut current.score_scratch);
            rest.ranked.sort_unstable_by_key(|hit| hit.1);
        }
    }
    assert_eq!(
        session.pending_rest.as_ref().map(|rest| &rest.ranked),
        full.pending_rest.as_ref().map(|rest| &rest.ranked),
        "{query}: score bits"
    );
    assert_eq!(
        session.take_rest_chunk(usize::MAX, 0),
        full.take_rest_chunk(usize::MAX, 0),
        "{query}: ranked order"
    );
    (actual.total, actual.typos, session.counters.rows_scored)
}

fn paired(root: &TestDir, hidden: bool) -> (Session, Session) {
    let scope = root.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, hidden);
    let mut full = Session::open_sync(scope, scope, hidden);
    full.index = Arc::clone(&session.index);
    full.priors = None;
    session.priors = None;
    (session, full)
}

#[test]
fn search_history_reuses_candidates_and_narrows_across_both_typo_steps() {
    let root = TestDir::new("search-history");
    root.dir("src/render_fr");
    for name in [
        "render_frame.rs",
        "render_frost.rs",
        "renamed.txt",
        "src/render_fr/image.rs",
        "other.txt",
    ] {
        root.file(name, "");
    }
    let (mut session, mut full) = paired(&root, false);
    let indexed = session.indexed();
    for text in [
        "r",
        "re",
        "ren",
        "rend",
        "rende",
        "render",
        "render_",
        "render_f",
        "render_fr",
    ] {
        let previous = session.last_matches.len();
        let (_, typos, scored) = compared(&mut session, &mut full, text);
        if matches!(text, "rend" | "render_fr") {
            assert!(!typos, "{text} has a basename prefix");
            assert!(previous < indexed);
            assert_eq!(scored, previous, "{text} needs only the prior candidates");
        }
    }
    for text in ["render_f", "render_", "render", "rende", "rend", "ren"] {
        let (_, _, scored) = compared(&mut session, &mut full, text);
        assert_eq!(scored, session.last_matches.len());
        assert!(scored < indexed, "{text} uses history");
    }
    // The seventh ancestor was evicted.
    assert_eq!(compared(&mut session, &mut full, "re").2, indexed);
}

#[test]
fn search_typo_step_falls_back_without_a_suppressing_match() {
    let root = TestDir::new("search-typo-step");
    for name in ["render_frame.rs", "r-e-n-d.txt", "aed.txt", "other.txt"] {
        root.file(name, "");
    }
    let (mut session, mut full) = paired(&root, false);
    let indexed = session.indexed();
    for text in [
        "red",
        "redn",
        "redne",
        "redner_f",
        "redner_fr",
        "ren",
        "aen",
        "aend",
    ] {
        let previous = session.last_matches.len();
        let (total, typos, scored) = compared(&mut session, &mut full, text);
        if matches!(text, "redn" | "redner_fr" | "aend") {
            assert!(typos && total > 0, "{text} shows a typo");
            assert_eq!(
                scored,
                previous + indexed,
                "{text} needs the complete index"
            );
        }
    }

    // A strict subsequence can show alongside typos and must not suppress them.
    let root = TestDir::new("search-weak-step");
    for name in ["a-b-c-d.txt", "abd.txt", "other.txt"] {
        root.file(name, "");
    }
    let (mut session, mut full) = paired(&root, false);
    compared(&mut session, &mut full, "abc");
    let (total, typos, scored) = compared(&mut session, &mut full, "abcd");
    assert_eq!((total, typos, scored), (2, true, session.indexed() + 1));
}

#[test]
fn search_history_is_invalidated_by_a_live_patch_and_hidden_mode() {
    let root = TestDir::new("search-history-patch");
    let old = root.file("render-a.txt", "");
    root.file(".render-secret.txt", "");
    let (mut session, mut full) = paired(&root, false);
    compared(&mut session, &mut full, "ren");
    compared(&mut session, &mut full, "rend");
    assert!(!session.history.is_empty());
    std::fs::rename(old, root.path().join("render-b.txt")).unwrap();
    assert!(session.apply_watch_deltas());
    assert!(session.history.is_empty());
    assert_eq!(
        compared(&mut session, &mut full, "ren").2,
        session.indexed()
    );
    compared(&mut session, &mut full, "rend");

    // A visibility change invalidates the snapshot even when its epoch and row count agree.
    session.hidden = true;
    full.hidden = true;
    assert_eq!(
        compared(&mut session, &mut full, "ren").2,
        session.indexed()
    );
    assert!(session.history.is_empty());

    // The wire changes hidden mode by reopening the session with a newly filtered index.
    session.close();
    let (mut session, mut full) = paired(&root, true);
    assert_eq!(compared(&mut session, &mut full, "ren").0, 2);
}

#[test]
fn search_history_cannot_outlive_partial_walk_growth() {
    let root = TestDir::new("search-history-growth");
    root.dir("held");
    let scope = root.path().to_str().unwrap();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_in("held");
    let (events, _received) = crate::backend::events::channel();
    let mut session = Session::open_async_with_probes(scope, scope, false, events, probes);
    parked
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap();
    let mut full = Session::open_sync(scope, scope, false);
    full.index = Arc::clone(&session.index);
    session.index.lock().unwrap().push("render-a", false);
    compared(&mut session, &mut full, "ren");
    compared(&mut session, &mut full, "rend");
    assert!(session.history.is_empty());
    session.index.lock().unwrap().push("render-b", false);
    assert_eq!(compared(&mut session, &mut full, "ren").0, 2);
    assert!(session.history.is_empty());
    release.send(()).unwrap();
    session.join_walk();

    // Publication can also change the row count without changing the mutation epoch.
    compared(&mut session, &mut full, "ren");
    compared(&mut session, &mut full, "rend");
    assert!(!session.history.is_empty());
    session.index.lock().unwrap().push("render-c", false);
    let (total, _, scored) = compared(&mut session, &mut full, "ren");
    assert_eq!((total, scored), (3, session.indexed()));
}

#[test]
fn search_empty_folder_answer_releases_history_storage() {
    let root = TestDir::new("search-history-empty");
    root.file("render_frame.rs", "");
    let (mut session, _) = paired(&root, false);
    session.query(1, "ren", 10).unwrap();
    session.query(2, "rend", 10).unwrap();
    assert!(!session.history.is_empty());
    assert!(session.claim_gen(3, "", 10));
    assert!(session.history.is_empty());
    assert_eq!(session.last_matches.capacity(), 0);
    session.query(4, "ren", 10).unwrap();
    assert_eq!(session.counters.rows_scored, session.indexed());
}

#[test]
fn search_broad_prefix_still_narrows_the_strict_row_pass() {
    let root = TestDir::new("search-broad-budget");
    let (mut session, mut full) = paired(&root, false);
    let indexed = searchindex::PARALLEL_ROWS_AT;
    {
        let mut index = session.index.lock().unwrap();
        for row in 0..indexed {
            let name = if row < indexed * 3 / 4 {
                "render"
            } else {
                "other"
            };
            index.push(format!("{name}-{row:05}.txt"), false);
        }
    }
    compared(&mut session, &mut full, "ren");
    let previous = session.last_matches.len();
    assert!(previous > indexed / 2);
    let (_, typos, scored) = compared(&mut session, &mut full, "rend");
    assert!(!typos);
    assert_eq!(scored, previous);
    let (_, typos, scored) = compared(&mut session, &mut full, "rendq");
    assert!(typos);
    assert_eq!(
        scored, indexed,
        "the broad equal-budget case uses the full pass"
    );
}
