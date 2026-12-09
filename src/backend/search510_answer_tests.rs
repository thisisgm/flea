use super::*;

use crate::backend::testdir::TestDir;

#[test]
fn search_510_walked_scores_only_appended_rows_and_matches_full_ranking() {
    for (query, first, second, third) in [
        ("alpha", ["one/alhpa", "z/axlxpxhxax", "noise"], ["b/alpha", "a/alpha", "alpha.txt"], ["d/alhpa", "c/alpha", "more"]),
        ("src/alp", ["src/xalp", "s/xrxc/alp", "noise"], ["src/alp", "src/alphabet", "src/z/alp"], ["src/alpha", "src/pal", "more"]),
        ("axl", ["a/x/l", "z/axxxl", "noise"], ["b/axxll", "a/axxll", "a/xl"], ["c/axxll", "d/axl", "more"]),
        ("tag:red alpha", ["z/alhpa", "alpha-unmarked", "noise"], ["b/alpha", "alpha-unmarked-two", "noise-two"], ["a/alpha", "alpha.txt", "d/alhpa"]),
    ] {
        let root = TestDir::new("search-510-score");
        let scope = root.path().to_str().unwrap();
        let terms = crate::backend::searchtags::Tags::terms(query);
        let tagged = !terms.tags.is_empty();
        if tagged {
            root.dir("folder");
            for row in first.into_iter().chain(second).chain(third) {
                if let Some((parent, _)) = row.rsplit_once('/') { root.dir(parent); }
                let file = root.file(row, "");
                if matches!(row, "z/alhpa" | "b/alpha" | "a/alpha" | "d/alhpa") {
                    crate::backend::tags::write_names(&file, &["Red".into()]).unwrap();
                }
            }
        }
        for count in [0, 1, 2, 10] {
            let mut session = Session::open_sync(scope, scope, false);
            session.priors = None;
            session.walk_done.store(false, Ordering::Relaxed);
            {
                let mut index = session.index.lock().unwrap();
                *index = Index::new();
                index.push("folder", true);
                for row in first { index.push(row, false); }
            }
            session.query(1, query, count).unwrap();
            for (rows, last_batch) in [(second, false), (third, true)] {
                for row in rows { session.index.lock().unwrap().push(row, false); }
                if tagged && last_batch {
                    session.tags.hold_read();
                    session.announced = false;
                    session.walk_done.store(true, Ordering::Release);
                }
                session.test_set_last_batch(Instant::now() - std::time::Duration::from_millis(BATCH_MS));
                assert!(session.poll_walked());
                let mut walked = session.re_answer_standing().unwrap();
                assert_eq!(session.counters.rows_scored, rows.len(), "standing query must score only appended rows");
                if query == "alpha" && !last_batch {
                    assert!(!walked.typos, "the next batch must reuse strict scores");
                }
                if tagged {
                    assert!(walked.walking);
                    assert_eq!(walked.total, 0, "names are still unread");
                    if !last_batch { continue; }
                    session.tags.release_read();
                    session.tags.wait_read();
                    assert!(session.poll_walked());
                    walked = session.re_answer_standing().unwrap();
                    assert_eq!(session.counters.rows_scored, 0, "tag landing must reuse text scores");
                    assert_eq!(walked.total, 2, "only the two tagged exact matches survive");
                }
                let mut fresh = Session::open_sync(scope, scope, false);
                fresh.priors = None;
                fresh.index = Arc::clone(&session.index);
                if tagged {
                    fresh.tags.prepare(&terms, &fresh.index, &fresh.scope, &fresh.body, false);
                    fresh.tags.wait_read();
                }
                let full = fresh.query(1, query, count).unwrap();
                assert_eq!(walked.rows, full.rows, "{query:?}, count {count}");
                assert_eq!(walked.total, full.total, "{query:?}, count {count}");
                assert_eq!(all_rows(&mut session, walked), all_rows(&mut fresh, full), "{query:?}, count {count}");
            }
        }
    }
}

fn all_rows(session: &mut Session, answer: Answer) -> Vec<(String, bool)> {
    let mut rows = answer.rows;
    if let Some(rest) = session.take_rest_chunk(usize::MAX, rows.len()) {
        rows.extend(rest);
    }
    rows
}
