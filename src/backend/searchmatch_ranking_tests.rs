use crate::backend::searchsession::Session;
use crate::backend::testdir::TestDir;

fn fixture() -> TestDir {
    let tree = TestDir::new("searchranking");
    for name in [
        "notebooks/markdown/paint.rs",
        "notebooks/markdown/store.rs",
        "notes/markdown paint.txt",
        "paint/markdown/other.rs",
        "notes/my report.pdf",
        "my/report.pdf",
        "staging/editor/components/render_frame.rs",
        "src/backend/searchwalk.rs",
        "src/backend/walkmounts.rs",
        "g2/pv2/archive/mod.rs",
        "src/ui_logic_pv2/archive.rs",
        "archive/2024/reports/quarterly_review.pdf",
        "notes/.hidden",
        "notes/secret_markdown_paint.rs",
        "notes/.markdown_paint",
        "src/ren_long_test_fixture.rs",
        "a/deep/path/render.rs",
        "a/deep/path/unlock.rs",
        "src/unlock.rs",
        "README.md",
        "long/path/x.md",
        "ui/OpenWithDialog.qml",
        "ui/RowDrag.qml",
        "ui/PreviewMarkdown.qml",
        "ui/PreviewMedia.qml",
        "ui/PreviewPdf.qml",
        "docs/the-preview-swap.md",
        "Documents/reference/architecture_diagram.svg",
        "archive/holiday_draft_06.rs",
        "src/archive.rs",
        "src/archivefree.rs",
        "src/archivefailure.rs",
        "src/markdown_figure_events.rs",
        "ui/MarkdownPane.qml",
        "tests/markdown-parse-count.qml",
        "sr/cache/archive_failure.rs",
    ] {
        let path = tree.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let contents = if name == "notes/.hidden" {
            "secret_markdown_paint.rs\n"
        } else {
            ""
        };
        std::fs::write(path, contents).unwrap();
    }
    tree
}

fn session(tree: &TestDir, hidden: bool) -> Session {
    let scope = tree.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, hidden);
    session.priors = None;
    session
}

#[test]
fn search_tokens_keep_literal_spaces_and_find_terms_in_either_order() {
    let tree = fixture();
    let mut search = session(&tree, false);
    let queries = [
        ("editor render", "staging/editor/components/render_frame.rs"),
        ("backend walk", "src/backend/searchwalk.rs"),
        ("pv2 archive", "g2/pv2/archive/mod.rs"),
        (
            "quarterly\u{2003}2024",
            "archive/2024/reports/quarterly_review.pdf",
        ),
        ("my report.pdf", "notes/my report.pdf"),
        ("markdown paint", "notes/markdown paint.txt"),
        ("paint markdown", "paint/markdown/other.rs"),
    ];
    for (r#gen, (query, want)) in queries.into_iter().enumerate() {
        let found = search.query(r#gen + 1, query, 1).unwrap();
        if query == "paint markdown" {
            let mut paths = found.rows;
            while let Some(rest) = search.take_rest_chunk(usize::MAX, paths.len()) {
                paths.extend(rest);
            }
            assert!(paths.iter().any(|(name, _, _)| name == want), "{paths:?}");
        } else {
            assert_eq!(found.rows[0].0, want, "{query}");
        }
    }
}

#[test]
fn search_tokens_rescan_on_whitespace_and_keep_dot_hidden_rules() {
    let tree = fixture();
    for hidden in [false, true] {
        let mut search = session(&tree, hidden);
        for (r#gen, query) in [
            "markdown",
            "markdown ",
            "markdown p",
            "markdown pa",
            "markdown store",
            "markdown paint",
        ]
        .into_iter()
        .enumerate()
        {
            let rows = search.query(r#gen + 1, query, 128).unwrap().rows;
            let has = |expected| rows.iter().any(|(path, _, _)| path == expected);
            assert_eq!(
                has("notebooks/markdown/paint.rs"),
                query != "markdown store",
                "{query}"
            );
            if query == "markdown paint" {
                assert!(!has("notebooks/markdown/store.rs"));
                assert_eq!(has("notes/.markdown_paint"), hidden);
                assert_eq!(has("notes/secret_markdown_paint.rs"), hidden);
            }
        }
    }
}

#[test]
fn search_compact_acronym_and_typo_ranks_keep_exact_and_extension_order() {
    let tree = fixture();
    let mut search = session(&tree, false);
    for (r#gen, (query, want)) in [
        ("ren", "a/deep/path/render.rs"),
        ("unlock.rs", "src/unlock.rs"),
        (".md", "README.md"),
        ("owd", "ui/OpenWithDialog.qml"),
        ("PrevMd", "ui/PreviewMarkdown.qml"),
        ("a_d", "Documents/reference/architecture_diagram.svg"),
        ("srchwlk", "src/backend/searchwalk.rs"),
        ("prvwpdf", "ui/PreviewPdf.qml"),
        ("archife.rs", "src/archive.rs"),
        ("arkive.rs", "src/archive.rs"),
        ("MrkdownPaen.qml", "ui/MarkdownPane.qml"),
    ]
    .into_iter()
    .enumerate()
    {
        let rows = search.query(r#gen + 1, query, 12).unwrap().rows;
        assert_eq!(
            rows.first().map(|row| row.0.as_str()),
            Some(want),
            "{query}: {rows:?}"
        );
    }
}

#[test]
fn search_loose_path_stays_visible_when_an_exact_basename_hides_typos() {
    let tree = fixture();
    let dir = tree.path().join("archife");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("archive.rs"), "").unwrap();
    std::fs::write(tree.path().join("archife.rs"), "").unwrap();

    let mut search = session(&tree, false);
    let answer = search.query(1, "archife.rs", 1).unwrap();
    assert_eq!(answer.rows[0].0, "archife.rs");
    let tail = search.take_rest_chunk(usize::MAX, 1).unwrap();
    assert!(tail.iter().any(|(name, _, _)| name == "archife/archive.rs"));
    assert!(!tail.iter().any(|(name, _, _)| name == "src/archive.rs"));
}

#[test]
fn search_compact_prefix_keeps_shallow_short_names_visible_while_typing() {
    let tree = fixture();
    for i in 0..12 {
        let dir = tree.path().join(format!("nested/component{i}/detail"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("preview.rs"), "").unwrap();
    }
    let mut search = session(&tree, false);
    for (r#gen, query) in [
        "pr", "pre", "prev", "previ", "previe", "preview", "previewp",
    ]
    .into_iter()
    .enumerate()
    {
        let rows = search.query(r#gen + 1, query, 10).unwrap().rows;
        assert!(
            rows.iter().any(|(name, _, _)| name == "ui/PreviewPdf.qml"),
            "{query}: {rows:?}"
        );
    }
}

#[test]
fn search_single_token_keeps_typo_and_exact_scores_with_surrounding_spaces() {
    use crate::backend::searchindex::{score_all, Index};
    use crate::backend::searchmatch::{Matcher, EXACT, TYPO, TYPO_EDIT};

    let mut index = Index::new();
    for path in ["README", "render_frame.rs", "my report.pdf"] {
        assert!(index.push(path, false));
    }
    index.finish();

    for (query, row, score) in [
        ("reamde ", 0, TYPO - TYPO_EDIT),
        (" render_frame.rs ", 1, EXACT),
        ("render_frame.rs ", 1, EXACT),
        ("my report.pdf", 2, EXACT),
    ] {
        let hits = score_all(&Matcher::new(query), &[row], &index);
        assert_eq!(hits, [(score, row)], "{query:?}");
    }
}

#[test]
fn search_hide_typos_moves_loose_fallback_to_its_own_class() {
    use crate::backend::searchindex::{class, class_counts, hide_typos, TYPO_CLASS};
    use crate::backend::searchmatch::{
        EXACT, LOOSE, LOOSE_FALLBACK_PENALTY, MAX_EDITS, SHADOW_TYPO, TYPO, TYPO_EDIT,
    };

    let typo = TYPO - TYPO_EDIT;
    let mut hits = vec![
        (EXACT, 0),
        (typo, 1),
        (typo - LOOSE_FALLBACK_PENALTY, 2),
        (SHADOW_TYPO - MAX_EDITS as i32 * TYPO_EDIT, 3),
    ];
    let mut counts = class_counts(&hits);
    assert_eq!(counts[TYPO_CLASS], 3);
    assert_eq!(hide_typos(&mut hits, &mut counts, MAX_EDITS), 2);
    assert_eq!(hits, [(EXACT, 0), (LOOSE, 2)]);
    assert_eq!(counts, class_counts(&hits));
    assert_eq!(counts[TYPO_CLASS], 0);
    assert_eq!(counts[class(LOOSE)], 1);
}

#[test]
fn search_tokens_rank_literal_filename_prefix_above_word_start() {
    use crate::backend::searchindex::{score_all, Index};
    use crate::backend::searchmatch::{Matcher, EXACT, PREFIX, WORD};

    let paths = [
        "a/my report",
        "b/my reporter.pdf",
        "c/old my report.pdf",
        "d/xmy report.pdf",
        "notes/my/report.pdf",
        "e/my report.pdf",
        "f/my report 2024 final archive copy.pdf",
        "g/old my report 2024 final archive copy.pdf",
        "h/my report/notes.txt",
    ];
    let mut index = Index::new();
    for path in paths {
        assert!(index.push(path, false));
    }
    index.finish();
    let rows: Vec<u32> = (0..paths.len() as u32).collect();
    let hits = score_all(&Matcher::new("my report"), &rows, &index);
    let score = |path: &str| {
        let row = paths.iter().position(|p| *p == path).unwrap() as u32;
        hits.iter().find(|hit| hit.1 == row).unwrap().0
    };
    let split = score("notes/my/report.pdf");
    let parent = score("h/my report/notes.txt");
    let inside = score("d/xmy report.pdf");
    assert_eq!(score("a/my report"), EXACT);
    assert!((PREFIX..EXACT).contains(&score("b/my reporter.pdf")));
    assert!((WORD..PREFIX).contains(&score("c/old my report.pdf")));
    assert!(
        inside < WORD && inside > parent && parent > split,
        "{inside} {parent} {split}"
    );
    assert!(score("e/my report.pdf") > score("f/my report 2024 final archive copy.pdf"));
    assert!(score("c/old my report.pdf") > score("g/old my report 2024 final archive copy.pdf"));
}
