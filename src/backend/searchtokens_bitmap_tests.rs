use super::*;
use crate::backend::searchprior::alloc_tests::count_allocations;
use crate::backend::testdir::TestDir;
use std::path::Path;

#[test]
fn tokens_match_exhaustive_path_scoring_after_live_patch() {
    let mut index = Index::new();
    for id in 0..130 {
        assert!(index.push(format!("static-{id}"), false));
    }
    for (path, dir) in [
        ("editor/render.rs", false),
        ("ed/itor_render.rs", false),
        ("render/editor.rs", false),
        ("editor/render/child.rs", false),
        ("editor/late", true),
        ("editor_render.rs", false),
        ("\u{212a}elvin/editor.rs", false),
    ] {
        assert!(index.push(path, dir));
    }
    index.finish();
    let root = TestDir::new("search-token-bitmap-patch");
    root.dir("editor");
    root.dir("editor/late");
    root.file("editor/late/render_extra.rs", "");
    root.file("editor/late/\u{212a}el.rs", "");
    assert!(index.patch_dir(root.path(), Path::new("editor/late"), false, "local"));

    for query in [
        "editor render",
        "render editor",
        "editor late/render",
        "editor kel",
        "\u{212a}el editor",
    ] {
        let matcher = Matcher::new(query);
        let tokens = &matcher.tokens;
        let mut path = Vec::new();
        let rows = Rows::All(index.len());
        let expected: Vec<_> = rows
            .iter(0..rows.len())
            .filter_map(|row| {
                let raw = index.raw(row as usize);
                if tokens
                    .terms
                    .iter()
                    .any(|term| subsequence_reach(&term.needle, &raw, 0) != term.needle.len())
                {
                    return None;
                }
                fold(&raw, &mut path);
                let base = path
                    .iter()
                    .rposition(|c| c.lower == '/')
                    .map_or(0, |at| at + 1);
                tokens
                    .rank(&matcher, &path, base, index.is_dir(row as usize))
                    .map(|score| (score, row))
            })
            .collect();
        assert!(!expected.is_empty(), "{query:?}");
        for threads in [1, 4] {
            assert_eq!(
                tokens.score(&matcher, &index, rows, threads),
                expected,
                "{query:?}"
            );
        }
    }
}

#[test]
fn token_live_chunk_scores_only_its_rows_without_index_tables() {
    let mut index = Index::new();
    assert!(index.push("editor_render_elsewhere.rs", false));
    for id in 1..(8192 + 64) {
        assert!(index.push(format!("static-{id}"), false));
    }
    let hit = index.len() as u32;
    assert!(index.push("editor/render.rs", false));
    index.finish();

    let matcher = Matcher::new("editor render");
    let tokens = &matcher.tokens;
    let rejected: Vec<_> = (8192..hit).collect();
    let (hits, allocations) =
        count_allocations(|| tokens.score(&matcher, &index, Rows::Subset(&rejected), 1));
    assert!(hits.is_empty());
    assert_eq!(
        allocations, 1,
        "only the per-term reach scratch is allocated"
    );

    let chunk: Vec<_> = (hit - 63..=hit).collect();
    let expected: Vec<_> = tokens
        .score(&matcher, &index, Rows::All(index.len()), 1)
        .into_iter()
        .filter(|&(_, row)| chunk.contains(&row))
        .collect();
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].1, hit);
    assert_eq!(
        tokens.score(&matcher, &index, Rows::Subset(&chunk), 1),
        expected
    );
}
