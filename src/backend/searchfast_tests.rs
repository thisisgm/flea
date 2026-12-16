use super::super::{score_cached, Rows};
use super::{Index, Matcher, QueryScratch, PARALLEL_SCORE_AT};
use crate::backend::searchmatch::tests::reference;
use crate::backend::searchsession::Session;
use crate::backend::testdir::TestDir;

#[test]
fn whole_name_groups_match_exhaustive_scoring_across_queries() {
    let mut index = Index::new();
    for id in 0..PARALLEL_SCORE_AT {
        assert!(index.push(format!("{id:04}"), false));
    }
    for path in [
        "\u{212a}elvin.txt",
        "caf\u{e9}.txt",
        "render_frame.rs",
        "archive-2024.txt",
        "editor/src/render.rs",
        "abxd/leaf",
    ] {
        assert!(index.push(path, false));
    }
    index.finish();

    let rows: Vec<_> = (0..index.len() as u32).collect();
    let mut scratch = QueryScratch {
        pinned_cores: Some(4),
        ..QueryScratch::default()
    };
    for (query, budget) in [
        ("", 0),
        ("k", 0),
        ("\u{212a}", 0),
        ("cafe", 1),
        ("redner", 1),
        ("axchivx-2024.txt", 2),
        ("editor/render", 2),
        ("edtor/render", 2),
        ("ab/le", 1),
    ] {
        let matcher = Matcher::new(query);
        assert_eq!(matcher.budget, budget, "{query:?}");
        let expected: Vec<_> = rows
            .iter()
            .filter_map(|&row| reference(query, &index.raw(row as usize)).map(|score| (score, row)))
            .collect();
        assert!(!expected.is_empty(), "fixture must exercise {query:?}");
        assert_eq!(
            score_cached(&matcher, Rows::All(index.len()), &index, &mut scratch),
            expected,
            "{query:?}"
        );
        if query == "k" {
            assert_ne!(scratch.names[0].generation, scratch.generation);
        }
    }
}

#[test]
fn wide_incremental_query_does_not_build_name_jobs() {
    let dir = TestDir::new("searchwide");
    let root = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(root, root, false);
    let mut index = Index::new();
    let count = 36_000;
    for id in 0..count {
        let stem = if id % 4 == 0 { "render" } else { "right" };
        assert!(index.push(format!("{stem}_{id}.txt"), false));
    }
    assert!(index.push("static.txt", false));
    index.finish();
    *session.index.lock().unwrap() = index;
    session.priors = None;
    session.score_scratch.pinned_cores = Some(4);

    assert_eq!(session.query(1, "r", 16).unwrap().total, count);
    let wide = session.query(2, "re", 16).unwrap();
    assert!(session.score_scratch.whole);
    assert_eq!(session.score_scratch.jobs.capacity(), 0);
    assert_eq!(session.score_scratch.row_workers.len(), 4);
    assert_eq!(wide.total, count / 4);

    let narrow = session.query(3, "ren", 16).unwrap();
    assert!(!session.score_scratch.whole);
    assert_eq!(session.counters.rows_scored, wide.total);
    assert_eq!(narrow.rows, wide.rows);
}
