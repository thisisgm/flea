use super::*;

#[test]
fn issue_719_list_outline_rtl_washes_and_bold_follow_the_leaf() {
    use crate::row::filename::tests::*;

    let mut cx = real_cx();
    let handle = open(&mut cx, held(Vec::new()), 760., 320.);
    handle
        .update(&mut cx, |_, window, _| {
            let layout = Layout::default();
            let blank = Arc::new(LineLayout::default());
            let shaping = Shaping {
                font: gpui::font("DejaVu Sans"),
                body: px(14.),
                caption: px(12.),
                name_cells: 32,
                advance: 8.43,
                ..Shaping::default()
            };
            for (parent, leaf, query, rtl) in [
                ("english", MATCH_NAME, MATCH_QUERY, true),
                ("\u{5d0}", "ab.txt", "b.t", false),
            ] {
                let facts = RowFacts {
                    name: format!("{parent}/{leaf}"),
                    depth: 1,
                    ..RowFacts::default()
                };
                let view = ListView {
                    query: query.into(),
                    ..ListView::default()
                };
                let env = PrepareEnv {
                    shaping: &shaping,
                    view: &view,
                    layout: &layout,
                    blank: &blank,
                };
                let prepared = prepare_cached(
                    &facts,
                    Extra::default(),
                    &env,
                    &mut CaptionCache::default(),
                    window,
                );
                assert_eq!(prepared.label, leaf);
                assert_eq!(prepared.rtl, rtl);
                let normal = prepared.name.line();
                let bold = bold_name(&prepared, &shaping, window);
                if rtl {
                    assert_eq!(
                        prepared.shaped_label.as_deref(),
                        Some("\u{5d0}\u{5d1}\u{2066}.txt\u{2069}")
                    );
                    assert_cross_suffix_match(
                        normal,
                        bold.line(),
                        &prepared.washes,
                        (&shaping.font, shaping.body),
                        window,
                    );
                } else {
                    assert!(prepared.shaped_label.is_none());
                    assert_eq!(normal.len, leaf.len());
                    assert_eq!(prepared.letters, [(1, 4)]);
                    assert_eq!(prepared.washes, [(glyph_x(normal, 1), glyph_x(normal, 4))]);
                    assert_eq!(bold.line().len, leaf.len());
                }
            }
        })
        .unwrap();
}

#[test]
fn issue_719_list_keeps_the_whole_rtl_match_at_ten_cells() {
    let facts = RowFacts {
        name: "\u{5d0}-long-prefix-needle.txt".into(),
        ..Default::default()
    };
    let shaping = Shaping {
        name_cells: 10,
        ..Default::default()
    };
    let (label, run, letters) = drawn_letters(&facts, Extra::default(), &shaping, "needle", None);
    let (start, end) = run.expect("a drawn match");
    assert_eq!(&label[start..end], "needle");
    assert_eq!(letters, [(start, end)]);
    assert!(row::cell_count(&label) <= 10);
}

#[test]
fn issue_719_list_rtl_link_keeps_the_whole_match_and_hidden_target_marker() {
    let facts = RowFacts {
        name: "\u{5d0}abcneedle".into(),
        link: Some("target".into()),
        ..Default::default()
    };
    assert_eq!(row::cell_count(&facts.name), 10);
    for (name_cells, query) in [(10, "needle"), (11, "needle"), (10, "abcneedle")] {
        let shaping = Shaping {
            name_cells,
            ..Default::default()
        };
        let (label, run, letters) = drawn_letters(&facts, Extra::default(), &shaping, query, None);
        let (start, end) = run.expect("a drawn match");
        assert_eq!(&label[start..end], query);
        assert_eq!(letters, [(start, end)]);
        assert!(label.ends_with('\u{2026}'));
        assert!(!label.contains(" -> "));
        assert!(row::cell_count(&label) <= name_cells);
    }
}

#[test]
fn issue_719_list_exact_fit_rtl_link_isolates_the_suffix_before_the_target_marker() {
    use crate::row::filename::tests::glyph_x;

    let mut cx = real_cx();
    let handle = open(&mut cx, held(Vec::new()), 760., 320.);
    handle
        .update(&mut cx, |_, window, _| {
            let layout = Layout::default();
            let blank = Arc::new(LineLayout::default());
            for (query, name_cells) in [("2026.mkv", 11), (".mkv", 7)] {
                let facts = RowFacts {
                    name: format!("\u{5d0}\u{5d1}\u{5d2}{query}"),
                    link: Some("target".into()),
                    ..Default::default()
                };
                let shaping = Shaping {
                    font: gpui::font("DejaVu Sans"),
                    body: px(14.),
                    caption: px(12.),
                    name_cells,
                    ..Default::default()
                };
                let view = ListView {
                    query: query.into(),
                    ..Default::default()
                };
                let (label, run, letters) =
                    drawn_letters(&facts, Extra::default(), &shaping, query, None);
                assert_eq!(label, format!("\u{5d0}\u{2026}{query}\u{2026}"));
                let (start, end) = run.unwrap();
                assert_eq!(&label[start..end], query);
                assert_eq!(letters, [(start, end)]);

                let env = PrepareEnv {
                    shaping: &shaping,
                    view: &view,
                    layout: &layout,
                    blank: &blank,
                };
                let prepared = prepare_cached(
                    &facts,
                    Extra::default(),
                    &env,
                    &mut CaptionCache::default(),
                    window,
                );
                let shown = format!("\u{5d0}\u{2026}\u{2066}{query}\u{2069}\u{2026}");
                assert_eq!(prepared.shaped_label.as_deref(), Some(shown.as_str()));
                let (start, end) = prepared.run.unwrap();
                assert_eq!(&shown[start..end], query);
                assert_eq!(prepared.letters, [(start, end)]);
                let normal = prepared.name.line();
                let bold = bold_name(&prepared, &shaping, window);
                for line in [normal, bold.line()] {
                    assert!((start..end - 1).all(|at| glyph_x(line, at) < glyph_x(line, at + 1)));
                    assert!(glyph_x(line, end + '\u{2069}'.len_utf8()) < glyph_x(line, start));
                }
                assert_eq!(
                    prepared.washes,
                    [(
                        glyph_x(normal, start),
                        glyph_x(normal, '\u{5d0}'.len_utf8())
                    )]
                );
            }
        })
        .unwrap();
}
