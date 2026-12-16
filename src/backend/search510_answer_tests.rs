use super::*;

use crate::backend::testdir::TestDir;

#[test]
fn search_510_walked_scores_only_appended_rows_and_matches_full_ranking() {
    for (query, first, second, third) in [
        (
            "alpha",
            ["one/alhpa", "z/axlxpxhxax", "noise"],
            ["b/alpha", "a/alpha", "alpha.txt"],
            ["d/alhpa", "c/alpha", "more"],
        ),
        (
            "src/alp",
            ["src/xalp", "s/xrxc/alp", "noise"],
            ["src/alp", "src/alphabet", "src/z/alp"],
            ["src/alpha", "src/pal", "more"],
        ),
        (
            "axl",
            ["a/x/l", "z/axxxl", "noise"],
            ["b/axxll", "a/axxll", "a/xl"],
            ["c/axxll", "d/axl", "more"],
        ),
        (
            "tag:red alpha",
            ["z/alhpa", "alpha-unmarked", "noise"],
            ["b/alpha", "alpha-unmarked-two", "noise-two"],
            ["a/alpha", "alpha.txt", "d/alhpa"],
        ),
    ] {
        let root = TestDir::new("search-510-score");
        let scope = root.path().to_str().unwrap();
        let terms = crate::backend::searchtags::Tags::terms(query);
        let tagged = !terms.tags.is_empty();
        if tagged {
            root.dir("folder");
            for row in first.into_iter().chain(second).chain(third) {
                if let Some((parent, _)) = row.rsplit_once('/') {
                    root.dir(parent);
                }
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
                for row in first {
                    index.push(row, false);
                }
            }
            session.query(1, query, count).unwrap();
            for (rows, last_batch) in [(second, false), (third, true)] {
                for row in rows {
                    session.index.lock().unwrap().push(row, false);
                }
                if tagged && last_batch {
                    session.tags.hold_read();
                    session.announced = false;
                    session.walk_done.store(true, Ordering::Release);
                }
                session.test_set_last_batch(
                    Instant::now() - std::time::Duration::from_millis(BATCH_MS),
                );
                assert!(session.poll_walked());
                let mut walked = session.re_answer_standing().unwrap();
                assert_eq!(
                    session.counters.rows_scored,
                    rows.len(),
                    "standing query must score only appended rows"
                );
                if query == "alpha" && !last_batch {
                    assert!(!walked.typos, "the next batch must reuse strict scores");
                }
                if tagged {
                    assert!(walked.walking);
                    assert_eq!(walked.total, 0, "names are still unread");
                    if !last_batch {
                        continue;
                    }
                    session.tags.release_read();
                    session.tags.wait_read();
                    assert!(session.poll_walked());
                    walked = session.re_answer_standing().unwrap();
                    assert_eq!(
                        session.counters.rows_scored, 0,
                        "tag landing must reuse text scores"
                    );
                    assert_eq!(walked.total, 2, "only the two tagged exact matches survive");
                }
                let mut fresh = Session::open_sync(scope, scope, false);
                fresh.priors = None;
                fresh.index = Arc::clone(&session.index);
                if tagged {
                    fresh
                        .tags
                        .prepare(&terms, &fresh.index, &fresh.scope, &fresh.body, false);
                    fresh.tags.wait_read();
                }
                let full = fresh.query(1, query, count).unwrap();
                assert_eq!(walked.rows, full.rows, "{query:?}, count {count}");
                assert_eq!(walked.total, full.total, "{query:?}, count {count}");
                assert_eq!(
                    all_rows(&mut session, walked),
                    all_rows(&mut fresh, full),
                    "{query:?}, count {count}"
                );
            }
        }
    }
}

#[test]
fn search_510_walked_defers_lower_classes_until_scroll() {
    let root = TestDir::new("search-510-deferred-walk");
    let scope = root.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    session.priors = None;
    session.walk_done.store(false, Ordering::Relaxed);
    let path_score = crate::backend::searchmatch::PENDING_PATH;
    let count = 2;
    {
        let mut index = session.index.lock().unwrap();
        index.push("alhpa", false);
        for row in 0..450 {
            index.push(format!("old/al/pha-{row}"), false);
        }
    }
    assert!(session.query(1, "alpha", count).unwrap().typos);
    {
        let mut index = session.index.lock().unwrap();
        for row in 0..40 {
            index.push(format!("rank-{row}/alpha"), false);
        }
        index.path_dp.store(0, Ordering::Relaxed);
    }
    assert!(!session.re_answer_standing().unwrap().typos);
    {
        let mut index = session.index.lock().unwrap();
        index.push("folder/alhpa", false);
        for row in 0..450 {
            index.push(format!("new/al/pha-{row}"), false);
        }
    }
    let walked = session.re_answer_standing().unwrap();
    assert!(!walked.typos);
    assert_eq!(walked.total, 940);
    assert_eq!(session.counters.rows_scored, 451);
    let cache = session.walk_scores.as_ref().unwrap();
    assert_eq!(
        cache.hits.iter().filter(|hit| hit.0 == path_score).count(),
        900,
        "walk chunks must keep low-ranked scores deferred"
    );
    assert_eq!(
        session
            .index
            .lock()
            .unwrap()
            .path_dp
            .load(Ordering::Relaxed),
        0,
        "an exact head needs no lower-class DP"
    );

    let mut fresh = Session::open_sync(scope, scope, false);
    fresh.priors = None;
    fresh.index = Arc::clone(&session.index);
    let full = fresh.query(1, "alpha", count).unwrap();
    assert_eq!(walked.rows, full.rows);
    assert_eq!(walked.total, full.total);
    let mut adopted = walked.rows.len();
    while let Some(chunk) = session.take_rest_chunk(adopted + 1, adopted) {
        assert_eq!(
            Some(&chunk),
            fresh.take_rest_chunk(adopted + 1, adopted).as_ref()
        );
        adopted += chunk.len();
    }
    assert_eq!(adopted, full.total);
    assert!(fresh.take_rest_chunk(adopted + 1, adopted).is_none());
}

fn all_rows(session: &mut Session, answer: Answer) -> Vec<crate::backend::searchreq::SearchRow> {
    let mut rows = answer.rows;
    if let Some(rest) = session.take_rest_chunk(usize::MAX, rows.len()) {
        rows.extend(rest);
    }
    rows
}

#[test]
fn search_walk_drops_typos_but_keeps_the_cached_loose_path() {
    use crate::backend::searchmatch::{EXACT, LOOSE, LOOSE_FALLBACK_PENALTY, TYPO, TYPO_EDIT};

    let root = TestDir::new("search-walk-loose-fallback");
    let scope = root.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    session.priors = None;
    session.walk_done.store(false, Ordering::Relaxed);
    {
        let mut index = session.index.lock().unwrap();
        assert!(index.push("archife/archive.rs", false));
        assert!(index.push("src/archive.rs", false));
    }

    let first = session.query(1, "archife.rs", 2).unwrap();
    assert!(first.typos);
    let typo = TYPO - TYPO_EDIT;
    assert_eq!(
        session.walk_scores.as_ref().unwrap().hits,
        [(typo - LOOSE_FALLBACK_PENALTY, 0), (typo, 1)]
    );

    assert!(session.index.lock().unwrap().push("archife.rs", false));
    let updated = session.re_answer_standing().unwrap();
    assert!(!updated.typos);
    assert_eq!(session.counters.rows_scored, 1);
    assert_eq!(
        session.walk_scores.as_ref().unwrap().hits,
        [(LOOSE, 0), (EXACT, 2)]
    );
    assert_eq!(
        updated.rows,
        [
            ("archife.rs".into(), false, false),
            ("archife/archive.rs".into(), false, false)
        ]
    );
}
