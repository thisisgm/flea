use super::*;
use crate::backend::searchindex::{self, score_cached, Index, Rows};
use crate::backend::searchmatch::{tests::reference, Matcher};
use crate::backend::searchprior::alloc_tests::count_allocations;
use std::collections::HashSet;

fn bounds(index: &Index, rows: &[u32]) -> (usize, usize) {
    let mut names = HashSet::new();
    let mut parents = HashSet::new();
    for &row in rows {
        names.insert(index.rows[row as usize].name);
        let mut parent = index.rows[row as usize].parent();
        while parent != searchindex::EMPTY && parents.insert(parent) {
            parent = index.blocks.record(parent).1;
        }
    }
    (names.len(), parents.len())
}

fn target(index: &Index) -> u32 {
    index
        .rows
        .iter()
        .position(|row| index.names.get(row.name) == b"render_frame.rs")
        .unwrap() as u32
}

#[test]
fn search_q2_scratch_work_follows_candidates_not_index_size() {
    for count in [100_000, 1_000_000] {
        let (index, _) = searchindex::fixture_tests::synthetic(count, false);
        let mut scratch = QueryScratch::default();
        score_cached(
            &Matcher::new("r"),
            Rows::All(index.len()),
            &index,
            &mut scratch,
        );
        let target = target(&index);
        for candidates in [
            vec![target],
            vec![index.len() as u32 - 1],
            vec![0, target, index.len() as u32 - 1],
            vec![],
        ] {
            let (names, parents) = bounds(&index, &candidates);
            for query in [
                "render_frame.rs",
                "qqqq",
                "editor/src/components/render",
                "redner_frame.rs",
            ] {
                score_cached(
                    &Matcher::new(query),
                    Rows::Subset(&candidates),
                    &index,
                    &mut scratch,
                );
                let counters = &scratch.counters;
                assert!(
                    counters.names_scored <= names,
                    "{count} {query}: {counters:?}, names={names}"
                );
                assert!(
                    counters.directory_reach <= parents,
                    "{count} {query}: {counters:?}, parents={parents}"
                );
                assert!(
                    counters.scratch_touched <= names + parents,
                    "{count} {query}: {counters:?}, slots={}",
                    names + parents
                );
            }
        }
        println!("Q2_COUNTERS entries={count}: candidate name and ancestor bounds passed");
    }
}

#[test]
fn search_q2_warm_sparse_scoring_allocates_only_its_output() {
    for count in [10_000, 100_000, 1_000_000] {
        let (index, _) = searchindex::fixture_tests::synthetic(count, false);
        let mut scratch = QueryScratch::default();
        score_cached(
            &Matcher::new("r"),
            Rows::All(index.len()),
            &index,
            &mut scratch,
        );
        let candidates = [target(&index)];
        for (query, expected) in [
            ("qqqq", 0),
            ("render_frame.rs", 1),
            ("editor/src/components/render", 1),
        ] {
            let matcher = Matcher::new(query);
            score_cached(&matcher, Rows::Subset(&candidates), &index, &mut scratch);
            let (hits, allocations) = count_allocations(|| {
                score_cached(&matcher, Rows::Subset(&candidates), &index, &mut scratch)
            });
            println!(
                "Q2_ALLOC entries={count} query={query:?} allocations={allocations} hits={}",
                hits.len()
            );
            assert_eq!(hits.len(), expected);
            assert!(
                allocations <= expected,
                "{count} {query}: {allocations} allocations, only the output may allocate"
            );
        }
    }
}

#[test]
fn search_q2_reused_scratch_preserves_full_first_query_and_changed_queries() {
    let mut scratch = QueryScratch::default();
    for round in 0..3 {
        let mut index = Index::new();
        for parent in [
            "a",
            "downloads",
            "projects/editor/src/components",
            "caf\u{e9}/CAF\u{c9}",
            "archive/2024",
        ] {
            for name in [
                "render_frame.rs",
                "helper.txt",
                "abcd1.svg",
                "caf\u{e8}.txt",
                "quarterly_review.pdf",
            ] {
                assert!(index.push(format!("{parent}/{name}"), false));
            }
        }
        if round > 0 {
            index.epoch = round;
            assert!(index.push("new-parent/renamed.txt", false));
        }
        let rows: Vec<_> = (0..index.len() as u32).rev().collect();
        for query in [
            "r",
            "redner_frame.rs",
            "editor/src/components/render",
            "dwnhelp",
            "caf\u{e9}",
            "archive/2024",
            ".svg",
            "",
            "zzzz",
        ] {
            let expected: Vec<_> = rows
                .iter()
                .filter_map(|&row| {
                    reference(query, &index.raw(row as usize)).map(|score| (score, row))
                })
                .collect();
            assert_eq!(
                score_cached(
                    &Matcher::new(query),
                    Rows::Subset(&rows),
                    &index,
                    &mut scratch
                ),
                expected,
                "round={round} {query}"
            );
            let subset: Vec<_> = rows.iter().copied().step_by(3).collect();
            let expected: Vec<_> = subset
                .iter()
                .filter_map(|&row| {
                    reference(query, &index.raw(row as usize)).map(|score| (score, row))
                })
                .collect();
            assert_eq!(
                score_cached(
                    &Matcher::new(query),
                    Rows::Subset(&subset),
                    &index,
                    &mut scratch
                ),
                expected,
                "subset round={round} {query}"
            );
        }
    }
}

#[test]
fn search_q2_replaced_arenas_and_generation_wrap_drop_query_results() {
    let mut scratch = QueryScratch::default();
    for parent in ["aaaa", "zzzz"] {
        let mut index = Index::new();
        assert!(index.push(format!("{parent}/leaf.txt"), false));
        assert!(index.push(format!("{parent}/other.txt"), false));
        for query in ["aaaa/leaf", "zzzz/leaf", "leaf", "qqqq"] {
            let expected: Vec<_> = (0..index.len() as u32)
                .filter_map(|row| {
                    reference(query, &index.raw(row as usize)).map(|score| (score, row))
                })
                .collect();
            assert_eq!(
                score_cached(
                    &Matcher::new(query),
                    Rows::Subset(&[0, 1]),
                    &index,
                    &mut scratch
                ),
                expected
            );
            scratch.generation = u32::MAX;
            assert_eq!(
                score_cached(
                    &Matcher::new(query),
                    Rows::Subset(&[0, 1]),
                    &index,
                    &mut scratch
                ),
                expected
            );
        }
    }
}

const TYPED_ROWS: usize = 100_000;

#[path = "searchscratch_pass_tests.rs"]
mod passes;

#[path = "searchscratch_resolve_tests.rs"]
mod resolve;

#[test]
fn search_scratch_releases_oversized_jobs() {
    let mut scratch = QueryScratch::default();
    scratch
        .jobs
        .resize(QueryScratch::RETAIN_CAPACITY * 2, (0, NO_SCORE, Own::NONE));
    scratch.end();
    assert!(scratch.jobs.capacity() <= QueryScratch::RETAIN_CAPACITY);
}
