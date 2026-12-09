use super::*;

use crate::backend::testdir::TestDir;

#[test]
fn search_510_walked_scores_only_appended_rows_and_matches_full_ranking() {
    let root = TestDir::new("search-510-score");
    let scope = root.path().to_str().unwrap();
    for (query, first, second) in [
        ("alpha", ["one/alhpa", "z/axlxpxhxax", "noise"], ["b/alpha", "a/alpha", "alpha.txt"]),
        ("src/alp", ["src/xalp", "s/xrxc/alp", "noise"], ["src/alp", "src/alphabet", "src/z/alp"]),
        ("axl", ["a/x/l", "z/axxxl", "noise"], ["b/axxll", "a/axxll", "a/xl"]),
    ] {
        for count in [0, 1, 2, 10] {
            let mut session = Session::open_sync(scope, scope, false);
            session.priors = None;
            session.walk_done.store(false, Ordering::Relaxed);
            session.index.lock().unwrap().push("folder", true);
            for row in first { session.index.lock().unwrap().push(row, false); }
            session.query(1, query, count).unwrap();
            for row in second { session.index.lock().unwrap().push(row, false); }
            session.test_set_last_batch(Instant::now() - std::time::Duration::from_secs(2));
            assert!(session.poll_walked());
            let walked = session.re_answer_standing().unwrap();
            let scored = session.counters.rows_scored;
            let mut walked_rows = walked.rows.clone();
            if let Some(rest) = session.take_rest_chunk(usize::MAX, walked_rows.len()) {
                walked_rows.extend(rest);
            }

            let mut fresh = Session::open_sync(scope, scope, false);
            fresh.priors = None;
            fresh.index = Arc::clone(&session.index);
            let full = fresh.query(1, query, count).unwrap();
            let mut full_rows = full.rows.clone();
            if let Some(rest) = fresh.take_rest_chunk(usize::MAX, full_rows.len()) {
                full_rows.extend(rest);
            }
            assert_eq!(walked.rows, full.rows, "{query:?}, count {count}");
            assert_eq!(walked.total, full.total, "{query:?}, count {count}");
            assert_eq!(walked_rows, full_rows, "{query:?}, count {count}");
            assert_eq!(scored, second.len(), "standing query must score only appended rows");
        }
    }
}
