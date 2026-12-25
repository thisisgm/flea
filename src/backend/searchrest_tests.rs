use super::*;
use crate::backend::searchindex::{
    path_compares, reset_path_compares, Index, QueryScratch, RankOrder,
};
use crate::backend::searchmatch::{ALIGNED, EXACT, NAME, PREFIX, WORD};
use proptest::prelude::*;
use std::path::Path;

// Exact pre-fix selection oracle: rebuilds RankOrder and runs select_nth + sort_by + drain per chunk.
fn old_take_ranked(
    ranked: &mut Vec<(i32, u32)>,
    take: usize,
    index: &Index,
    slash: bool,
) -> Vec<SearchRow> {
    let take = take.min(ranked.len());
    if take == 0 {
        return Vec::new();
    }
    let order = RankOrder::new(index, ranked, slash);
    if take < ranked.len() {
        ranked.select_nth_unstable_by(take - 1, |a, b| order.cmp(index, a, b));
        ranked[..take].sort_by(|a, b| order.cmp(index, a, b));
    } else {
        ranked.sort_by(|a, b| order.cmp(index, a, b));
    }
    let taken: Vec<(i32, u32)> = ranked.drain(..take).collect();
    taken
        .iter()
        .map(|&(_, row)| index.result(row as usize))
        .collect()
}

fn rest_for(ranked: Vec<(i32, u32)>, below: Vec<(i32, u32)>, query: &str) -> Rest {
    let scope = Path::new("/");
    let total = ranked.len() + below.len();
    Rest::held(ranked, below, query, None, scope, scope, total).unwrap()
}

#[test]
fn search_rest_scroll_does_not_rerank_untouched_tail_per_chunk() {
    let mut index = Index::new();
    let total = 16_000u32;
    for i in 0..total {
        let id = (i.wrapping_mul(7919)) % total;
        assert!(index.push(format!("file_{id:05}.txt"), false));
    }
    let hits: Vec<(i32, u32)> = (0..total).map(|row| (PREFIX, row)).collect();
    let mut oracle_hits = hits.clone();
    let mut rest = rest_for(hits, Vec::new(), "f");

    reset_path_compares();
    let mut got = Vec::new();
    let mut per_chunk = Vec::new();
    for _ in 0..20 {
        let before = path_compares();
        let rows = rest.take_ranked(350, &index).0;
        per_chunk.push(path_compares() - before);
        assert_eq!(rows.len(), 350);
        got.extend(rows);
    }
    let total_compares = path_compares();

    // Old take_ranked re-partitions all remaining rows per chunk (~671k compares across 20 pages).
    // Ready blocks rank once per 4,096+ rows and serve later pages at 0 compares.
    assert!(
        total_compares < 250_000,
        "20 pages of 350 over 16k tied hits should not re-partition every chunk: got {total_compares} compares ({per_chunk:?})"
    );
    assert_eq!(
        per_chunk[1], 0,
        "the second page past the head pops directly from the ready block: {per_chunk:?}"
    );
    let zero_chunks = per_chunk.iter().skip(1).filter(|&&c| c == 0).count();
    assert!(
        zero_chunks >= 15,
        "most pages pop from ready with zero comparisons: zero_chunks={zero_chunks} ({per_chunk:?})"
    );

    let want = old_take_ranked(&mut oracle_hits, 20 * 350, &index, false);
    assert_eq!(got, want, "every scrolled row must match the old order");
}

#[test]
fn search_rest_slash_family_matches_oracle_across_chunks_and_compaction() {
    let mut index = Index::new();
    let entries = [
        ("alpha", true),
        ("alpha/beta", true),
        ("alpha/beta/a.rs", false),
        ("alpha/beta/zzzz.rs", false),
        ("alpha/mid.rs", false),
        ("alpha/z_dir", true),
        ("alpha/z_dir/k.rs", false),
        ("gamma", true),
        ("gamma/b.rs", false),
        ("gamma/sub", true),
        ("gamma/sub/deep.rs", false),
        ("delta/file.rs", false),
    ];
    for &(path, dir) in &entries {
        assert!(index.push(path, dir));
    }
    let hits: Vec<(i32, u32)> = (0..entries.len() as u32).map(|row| (PREFIX, row)).collect();
    let mut oracle_hits = hits.clone();
    let mut rest = rest_for(hits, Vec::new(), "a/b");

    let mut got = Vec::new();
    let mut want = Vec::new();
    got.extend(rest.take_ranked(3, &index).0);
    want.extend(old_take_ranked(&mut oracle_hits, 3, &index, true));
    // Freezing compacts arena IDs while preserving row indices.
    index.freeze_rows();
    while rest.len() > 0 {
        let step = index
            .with_frozen(|frozen| rest.take_ranked(2, frozen).0)
            .unwrap();
        got.extend(step);
        want.extend(old_take_ranked(&mut oracle_hits, 2, &index, true));
    }
    assert_eq!(
        got, want,
        "slash family order must stay identical across chunks and compaction"
    );
}

#[test]
fn search_rest_slash_family_matches_oracle_across_multiple_ready_blocks() {
    let mut index = Index::new();
    // Over 9,000 nested dirs+files so scrolling crosses multiple READY_MIN (4,096) block refills.
    let mut total = 0u32;
    for d in 0..300u32 {
        let dir = format!("pkg_{:03}/src", (d.wrapping_mul(97)) % 300);
        assert!(index.push(&dir, true));
        total += 1;
        for f in 0..30u32 {
            let file = format!("{dir}/mod_{:02}_{:04}.rs", f % 7, (d * 30 + f) % 9000);
            assert!(index.push(file, false));
            total += 1;
        }
    }
    let hits: Vec<(i32, u32)> = (0..total)
        .map(|row| (PREFIX + (row % 3) as i32, row))
        .collect();
    let mut oracle_hits = hits.clone();
    let mut rest = rest_for(hits, Vec::new(), "src/mod");

    let mut got = Vec::new();
    let mut want = Vec::new();
    for chunk in [350usize, 700, 1400, 2800, 5600] {
        got.extend(rest.take_ranked(chunk, &index).0);
        want.extend(old_take_ranked(&mut oracle_hits, chunk, &index, true));
    }
    assert_eq!(got.len(), total as usize);
    assert_eq!(
        got, want,
        "multi-block slash scroll must match old selection row for row"
    );
}

#[test]
fn search_rest_promote_handles_lower_classes_and_synthetic_overlap() {
    let mut index = Index::new();
    for i in 0..20u32 {
        assert!(index.push(format!("dir/name_{i:02}.rs"), false));
    }
    let high: Vec<(i32, u32)> = (0..8).map(|r| (EXACT, r)).collect();
    let low: Vec<(i32, u32)> = (8..20).map(|r| (NAME, r)).collect();
    let mut rest = rest_for(high.clone(), low.clone(), "name");
    let mut scratch = QueryScratch::default();

    // First chunk fills `ready` from class 0; promoting class 1 keeps `ready` intact because scores stay strictly lower.
    let mut got = rest.take_ranked(3, &index).0;
    assert_eq!(rest.ready.len(), 5);
    rest.promote(20, &index, &mut scratch);
    assert_eq!(
        rest.ready.len(),
        5,
        "strictly lower promoted class leaves ready intact"
    );
    while rest.len() > 0 {
        got.extend(rest.take_ranked(4, &index).0);
    }

    let mut oracle_rest = rest_for(high, low, "name");
    let mut oracle_scratch = QueryScratch::default();
    oracle_rest.promote(20, &index, &mut oracle_scratch);
    let mut combined = oracle_rest.ranked.clone();
    let want = old_take_ranked(&mut combined, 20, &index, false);
    assert_eq!(got, want);

    // Synthetic overlap where promoted hits have score >= worst ready score: ready merges back into ranked.
    let mut overlap = rest_for(
        vec![(ALIGNED, 0), (ALIGNED, 1), (ALIGNED, 2), (ALIGNED, 3)],
        vec![(EXACT, 4), (EXACT, 5)],
        "name",
    );
    let mut got_ov = overlap.take_ranked(1, &index).0;
    assert_eq!(overlap.ready.len(), 3);
    overlap.promote(6, &index, &mut scratch);
    assert!(
        overlap.ready.is_empty(),
        "overlapping score puts ready back into ranked before re-ranking"
    );
    while overlap.len() > 0 {
        got_ov.extend(overlap.take_ranked(2, &index).0);
    }
    assert_eq!(got_ov.len(), 6);
    assert!(got_ov[1].0.ends_with("name_04.rs") || got_ov[1].0.ends_with("name_05.rs"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn search_rest_matches_old_selection_oracle_across_queries_ties_and_chunks(
        query_kind in 0u8..3,
        seed_rows in prop::collection::vec((0u8..5, 0u8..6, any::<bool>(), 0u8..4), 5..90),
        chunk_sizes in prop::collection::vec(1usize..18, 1..20),
    ) {
        let mut index = Index::new();
        let dirs = ["a", "a/b", "c", "c/d", "a/b/e"];
        let stems = ["foo", "bar", "foo_bar", "baz", "qux", "f"];
        let mut pushed = 0u32;
        for (i, &(d, s, is_dir, _)) in seed_rows.iter().enumerate() {
            let path = if is_dir {
                format!("{}/d_{}_{}", dirs[d as usize], stems[s as usize], i)
            } else {
                format!("{}/{}_{}.txt", dirs[d as usize], stems[s as usize], i)
            };
            if index.push(path, is_dir) {
                pushed += 1;
            }
        }
        prop_assume!(pushed >= 2);
        let (query, slash) = match query_kind {
            0 => ("foo", false),
            1 => ("a/foo", true),
            _ => ("foo txt", false),
        };
        let scores = [EXACT, PREFIX, WORD, NAME];
        let hits: Vec<(i32, u32)> = (0..pushed)
            .map(|row| (scores[seed_rows[row as usize].3 as usize], row))
            .collect();
        let mut oracle_hits = hits.clone();
        let mut rest = rest_for(hits, Vec::new(), query);

        let mut got = Vec::new();
        let mut want = Vec::new();
        let mut ci = 0usize;
        while rest.len() > 0 {
            let take = chunk_sizes[ci % chunk_sizes.len()];
            ci += 1;
            got.extend(rest.take_ranked(take, &index).0);
            want.extend(old_take_ranked(&mut oracle_hits, take, &index, slash));
        }
        prop_assert_eq!(got, want);
    }
}
