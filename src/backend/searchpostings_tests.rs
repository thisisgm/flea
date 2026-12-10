use super::plan::{SELECTIVE_CAP, SELECTIVE_DIVISOR};
use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::ffi::OsStrExt;

fn assert_scores(index: &Index, query: &str, sparse: bool) {
    let full = Rows::All(index.len());
    let ids: Vec<_> = (0..index.len() as u32).collect();
    let scan = Rows::Subset(&ids);
    let mut scratch = QueryScratch::default();
    let matcher = Matcher::new(query);
    let actual = score_cached(&matcher, full, index, &mut scratch);
    let expected = score_cached(&matcher, scan, index, &mut QueryScratch::default());
    assert_eq!(actual, expected, "{query}");
    if sparse {
        let limit = (index.len() / SELECTIVE_DIVISOR).min(SELECTIVE_CAP);
        assert!(scratch.counters.row_candidates <= limit, "{query}");
    }

    let matcher = Matcher::deferred(query);
    let actual = score_shown(&matcher, full, index, &mut scratch);
    let expected = score_shown(&matcher, scan, index, &mut QueryScratch::default());
    assert_eq!(actual, expected, "{query}");
}

fn seed(index: &mut Index) {
    for row in 0..4096 {
        assert!(index.push(format!("boxes/{:02}/aa_{row:04}.txt", row / 64), false));
    }
}

#[test]
fn search_postings_preserve_basename_and_cross_path_scores() {
    let mut index = Index::new();
    seed(&mut index);
    for path in [
        "editor/src/components/render_frame.rs",
        "archive/2024/client/reports/quarterly_review.pdf",
        "odd/render_frame.rs",
        "root/needle/final",
        "caf\u{e9}/\u{212a}elvin.txt",
    ] {
        assert!(index.push(path, false));
    }
    assert!(index.push(OsStr::from_bytes(b"outside/raw_\xff.txt"), false));

    assert!(index.postings.is_none());
    assert_scores(&index, "editor/src/components/render", false);
    index.finish();
    assert!(index.postings.is_some());
    for (query, sparse) in [
        ("render_frame.rs", true),
        ("redner_frame.rs", true),
        ("editor/src/components/render", true),
        ("editr/src/components/render", true),
        ("archive/2024/client/reports/quarterly", true),
        ("needlefinal", true),
        ("caf\u{e9}/kelvin", false),
        ("outside/raw_\u{fffd}", false),
        ("editor render", false),
        ("aa", false),
        ("zzzqxj999notfound", true),
    ] {
        assert_scores(&index, query, sparse);
    }
}

#[test]
fn search_postings_match_full_rankings_across_reused_scratch_queries() {
    let mut index = Index::new();
    seed(&mut index);
    assert!(index.push("editor/src/components/render_frame.rs", false));
    assert!(index.push("odd/render_frame.rs", false));
    index.finish();
    assert!(index.postings.is_some());

    let full = Rows::All(index.len());
    let ids: Vec<_> = (0..index.len() as u32).collect();
    let scan = Rows::Subset(&ids);
    let limit = (index.len() / SELECTIVE_DIVISOR).min(SELECTIVE_CAP);
    let mut scratch = QueryScratch::default();
    for deferred in [false, true] {
        for query in [
            "render_frame.rs",
            "aa",
            "zzzqxj999notfound",
            "redner_frame.rs",
            "editor/src/components/render",
            "aa_4095.txt",
        ] {
            let matcher = if deferred {
                Matcher::deferred(query)
            } else {
                Matcher::new(query)
            };
            let rank = |rows, scratch: &mut QueryScratch| {
                let (mut hits, typos) = if deferred {
                    score_shown(&matcher, rows, &index, scratch)
                } else {
                    (score_cached(&matcher, rows, &index, scratch), true)
                };
                resolve(&matcher, &index, scratch, &mut hits);
                hits.sort_unstable_by(|a, b| rank_cmp(&index, a, b));
                (hits, typos)
            };

            let actual = rank(full, &mut scratch);
            let expected = rank(scan, &mut QueryScratch::default());
            assert_eq!(actual, expected, "{query}, deferred={deferred}");
            assert_eq!(actual.0.is_empty(), query == "zzzqxj999notfound", "{query}");
            if query == "aa" {
                assert_eq!(scratch.counters.row_candidates, index.len(), "{query}");
            } else {
                assert!(scratch.counters.row_candidates <= limit, "{query}");
            }
        }
    }
}

#[test]
fn search_postings_skip_parent_plan_for_broad_basename_matches() {
    let mut index = Index::new();
    seed(&mut index);
    assert!(index.push("root/needle/final", false));
    index.finish();
    let postings = index.postings.as_ref().unwrap();

    let full = Rows::All(index.len());
    let limit = (index.len() / SELECTIVE_DIVISOR).min(SELECTIVE_CAP);
    let mut scratch = QueryScratch::default();
    let mut plan = RowPlan::default();
    for (query, selective) in [("needlefinal", true), ("a", false)] {
        let matcher = Matcher::new(query);
        let gates = RowGates {
            parents: &[],
            needle_len: matcher.needle.len(),
            path_edits: 0,
            first_bits: searchbits::mask(&query.as_bytes()[..1]),
            pending: PENDING_PATH,
            tier: NAME,
        };
        scratch.begin(&index);
        scratch.names(&matcher, None, full, &index);
        let basename_rows = scratch
            .matched_names()
            .unwrap()
            .map(|id| postings.rows(id as usize).len())
            .sum::<usize>();
        assert_eq!(basename_rows <= limit, selective, "{query}");
        assert_eq!(
            plan.prepare(&matcher, full, &index, &mut scratch, &gates),
            selective,
            "{query}"
        );
        if selective {
            assert_eq!(basename_rows, 0);
            assert!(plan.parents.iter().any(|&eligible| eligible));
            assert_eq!(plan.candidates, [index.len() as u32 - 1]);
            assert_scores(&index, query, true);
        } else {
            assert!(
                plan.parents.is_empty(),
                "broad basename query built parents"
            );
        }
    }
}

#[test]
fn search_postings_refuse_reused_scratch_without_a_whole_name_pass() {
    let mut index = Index::new();
    assert!(index.push("needle", false));
    seed(&mut index);
    index.finish();
    assert!(index.postings.is_some());

    let matcher = Matcher::new("needle");
    let full = Rows::All(index.len());
    let gates = RowGates {
        parents: &[],
        needle_len: matcher.needle.len(),
        path_edits: 0,
        first_bits: searchbits::mask(b"n"),
        pending: PENDING_PATH,
        tier: NAME,
    };
    let mut scratch = QueryScratch::default();
    let mut plan = RowPlan::default();
    scratch.begin(&index);
    scratch.names(&matcher, None, full, &index);
    assert!(scratch.matched_names().is_some());
    assert!(plan.prepare(&matcher, full, &index, &mut scratch, &gates));

    scratch.begin(&index);
    let exposed_after_begin = scratch.matched_names().is_some();
    let planned_after_begin = plan.prepare(&matcher, full, &index, &mut scratch, &gates);
    let parents_after_begin = plan.parents.len();

    scratch.names(&matcher, None, full, &index);
    assert!(scratch.matched_names().is_some());
    scratch.begin(&index);
    scratch.names(&matcher, None, Rows::Subset(&[0]), &index);
    // Check the subset first so each removed guard fails at its own assertion.
    assert!(scratch.matched_names().is_none(), "after partial name pass");
    assert!(!plan.prepare(&matcher, full, &index, &mut scratch, &gates));
    assert!(!exposed_after_begin, "after begin without a name pass");
    assert!(!planned_after_begin);
    assert_eq!(parents_after_begin, 0, "after begin without a name pass");
    assert!(plan.parents.is_empty(), "after partial name pass");
}

#[test]
fn search_postings_bypass_swapped_rows_and_rebuild_after_compaction() {
    let fixture = TestDir::new("search-postings-patch");
    fixture.dir("hot");
    let old = fixture.file("hot/needle-old", "");
    let mut index = Index::new();
    assert!(index.push("hot", true));
    assert!(index.push("hot/needle-old", false));
    seed(&mut index);
    index.finish();
    let needle = |index: &Index| {
        score_cached(
            &Matcher::new("needle"),
            Rows::All(index.len()),
            index,
            &mut QueryScratch::default(),
        )
        .into_iter()
        .map(|(_, id)| index.raw(id as usize))
        .collect::<Vec<_>>()
    };
    assert_eq!(needle(&index), [b"hot/needle-old".to_vec()]);

    let new = fixture.path().join("hot/needle-new");
    std::fs::rename(old, new).unwrap();
    assert!(index.patch_dir(fixture.path(), Path::new("hot"), false, ""));
    assert!(index.postings.is_none());
    assert_eq!(needle(&index), [b"hot/needle-new".to_vec()]);
    assert_scores(&index, "aa_4095.txt", false);

    // Cross the reclamation threshold without changing the live row set.
    index.retired_bytes = 2 * 1024 * 1024;
    assert!(index.patch_dir(fixture.path(), Path::new("hot"), false, ""));
    assert_eq!(index.compactions, 1);
    assert!(index.postings.is_some());
    assert_eq!(needle(&index), [b"hot/needle-new".to_vec()]);
    assert_scores(&index, "aa_4095.txt", true);
}
