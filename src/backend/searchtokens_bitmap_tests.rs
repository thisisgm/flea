use super::*;
use crate::backend::testdir::TestDir;
use std::path::Path;

#[test]
fn token_bitmaps_match_exhaustive_path_scoring_after_live_patch() {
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
