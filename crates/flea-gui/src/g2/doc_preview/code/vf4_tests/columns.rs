use super::*;
use flea::jsondoc::Json;
use gpui::AppContext as _;

fn draw_columns(app: &mut gpui::TestAppContext, handle: gpui::WindowHandle<CodeView>) {
    app.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
    })
    .expect("draw the Columns view");
}

#[test]
fn columns_language_capture_keeps_scrolled_paragraph_text() {
    let (mut app, handle) = mount_columns_view(240., 89.);
    draw_columns(&mut app, handle);
    let rows = handle
        .update(&mut app, |code, _, cx| {
            let cells = code.text_cells(code.advance.expect("mounted font advance"));
            let rows: Vec<_> = (0..101)
                .map(|row| {
                    let marker = if row == 71 {
                        "SCROLLED".into()
                    } else {
                        format!("ROW{row:03}")
                    };
                    format!("{marker}{}", "z".repeat(cells - marker.len()))
                })
                .collect();
            open_paragraph(code, rows.concat(), cx);
            rows
        })
        .expect("open the paragraph");
    let mut overlap = 0;
    let mut reverse = 0;
    for (top, scroll) in [
        (0, 0),
        (64, 64),
        (69, 5),
        (71, 2),
        (70, -1),
        (69, -1),
        (68, -1),
        (67, -1),
        (66, -1),
        (65, -1),
    ] {
        let before = handle
            .update(&mut app, |code, _, cx| {
                if scroll != 0 {
                    code.scroll_rows(scroll, cx);
                }
                code.cache.shaped()
            })
            .expect("scroll the paragraph");
        draw_columns(&mut app, handle);
        let built = handle
            .update(&mut app, |code, _, _| {
                assert_eq!((code.top, code.offset), (0, top as f32 * code.metrics.row));
                if top == 71 {
                    let prepared = code.prepared(0).expect("scrolled paragraph window");
                    assert_eq!(prepared.row_offset, 71);
                    assert!(prepared.byte_offset > 0);
                }
                let mut bodies: Vec<_> =
                    rows[top..top + 3].iter().cloned().map(Json::Str).collect();
                let cut = &rows[top + 3];
                bodies.push(Json::Str(cut[..cut.len() - 1].into()));
                bodies.push(Json::Str(String::new()));
                assert_eq!(
                    code.language_capture().get("bodies"),
                    Some(&Json::Arr(bodies)),
                    "captured bodies at top {top}"
                );
                code.cache.shaped() - before
            })
            .expect("read the scrolled capture");
        if top == 71 {
            overlap = built;
        }
        if scroll == -1 {
            reverse += built;
        }
    }
    assert!(
        overlap == 3 && reverse <= 7,
        "top 71 built {overlap} rows and six reverse steps built {reverse} rows"
    );
}

#[test]
fn columns_language_capture_keeps_text_after_a_clipped_grapheme() {
    let (mut app, handle) = mount_columns_view(240., 89.);
    let cluster = format!("a{}", "\u{301}".repeat(128));
    handle
        .update(&mut app, |code, _, cx| {
            open_paragraph(code, format!("first line\n{cluster}TAIL"), cx);
        })
        .expect("open the paragraph with a clipped cluster");
    draw_columns(&mut app, handle);
    handle
        .update(&mut app, |code, _, _| {
            let capture = code.language_capture();
            assert_eq!(
                capture.get("bodies"),
                Some(&Json::Arr(vec![
                    Json::Str("first line".into()),
                    Json::Str(cluster[..63].into()),
                    Json::Str("TAIL".into()),
                ]))
            );
        })
        .expect("read the clipped cluster capture");
}

fn shape_plain(
    code: &CodeView,
    window: &gpui::Window,
    prepared: &Prepared,
    cells: usize,
    row: usize,
    continuation: bool,
) -> shape::Shaped {
    let shaping = shape::Shaping {
        font: code.typeface.font.clone(),
        body: code.typeface.body,
        caption: code.typeface.caption,
        cells,
        wrap: true,
        numbered: false,
        scale: window.scale_factor(),
    };
    shape::shape_row(window, &shaping, prepared, row, 1, continuation)
}

#[test]
fn columns_keep_all_decomposed_vietnamese_and_shape_the_final_piece() {
    with_columns_view(240., 89., |code, window, _, _| {
        let letters = "a\u{302}\u{301}".repeat(19);
        let expected = format!("{letters}!");
        let line = plain::prepare_window(&[(0, expected.clone())], 20, 0, 2);
        assert_eq!(expected.len(), 96);
        assert_eq!(line.text, expected);
        assert_eq!(line.total_rows, 1);
        assert!(!line.cut);
        let shaped = shape_plain(code, window, &line, 20, 0, false);
        let piece = shaped.pieces.last().expect("shaped Vietnamese");
        assert_eq!((piece.start, piece.len), (0, 96));

        let line = plain::prepare_window(&[(0, letters), (2, "!".into())], 20, 0, 2);
        let shaped = shape_plain(code, window, &line, 20, 0, false);
        let piece = shaped.pieces.last().expect("styled punctuation");
        assert_eq!((piece.start, piece.len, piece.ink), (95, 1, 2));
    });
}

#[test]
fn columns_shape_exact_offsets_on_both_sides_of_a_clipped_grapheme() {
    with_columns_view(240., 89., |code, window, _, _| {
        let cluster = format!("a{}", "\u{301}".repeat(128));
        let tail_at = cluster.len();
        let runs = [(0, format!("{cluster}TAIL"))];
        let kept = &cluster[..63];
        let same_row = plain::prepare_window(&runs, 8, 0, 2);
        assert_eq!(same_row.total_rows, 1);
        assert_eq!(same_row.text, format!("{kept}TAIL"));
        let shaped = shape_plain(code, window, &same_row, 8, 0, false);
        assert_eq!(shaped.pieces.len(), 2);
        assert_eq!((shaped.pieces[0].start, shaped.pieces[0].len), (0, 63));
        assert_eq!((shaped.pieces[1].start, shaped.pieces[1].len), (tail_at, 4));
        assert_eq!(shaped.pieces[1].run.line().len, 4);

        let next_row = plain::prepare_window(&runs, 1, 0, 2);
        assert_eq!(&next_row.text[next_row.rows[1].clone()], "T");
        let shaped = shape_plain(code, window, &next_row, 1, 1, false);
        assert_eq!((shaped.pieces[0].start, shaped.pieces[0].len), (tail_at, 1));
    });
}

#[test]
fn columns_ellipsis_starts_after_a_clipped_grapheme_at_row_end() {
    with_columns_view(240., 89., |code, window, _, _| {
        let cluster = format!("a{}", "\u{301}".repeat(128));
        let runs = [(0, format!("{cluster}\u{754c}"))];
        let line = plain::prepare_window(&runs, 2, 0, 1);
        assert!(line.cut);
        let row = &line.rows[0];
        assert_eq!(&line.text[row.clone()], &cluster[..63]);
        assert_eq!(line.source_end(&(row.end..row.end)), cluster.len());
        assert_eq!(line.source_end(&(0..1)), 1);
        let shaped = shape_plain(code, window, &line, 2, 0, true);
        let ellipsis = shaped.pieces.last().expect("shaped ellipsis");
        assert_eq!((ellipsis.start, ellipsis.len), (cluster.len(), 0));
    });
}

#[test]
fn columns_ellipsis_keeps_a_clipped_prepend_separate_from_the_next_unit() {
    with_columns_view(240., 89., |code, window, _, _| {
        let prefix = "\u{0600}".repeat(40);
        let runs = [(0, format!("{prefix}1x"))];
        let line = plain::prepare_window(&runs, 42, 0, 1);
        assert_eq!(line.text, format!("{}x", &prefix[..64]));
        // Give the cut row exactly one more cell than the retained Prepend prefix.
        let shaped = shape_plain(code, window, &line, 33, 0, true);
        assert_eq!(shaped.pieces.len(), 2);
        assert_eq!((shaped.pieces[0].start, shaped.pieces[0].len), (0, 64));
        assert_eq!(
            (shaped.pieces[1].start, shaped.pieces[1].len),
            (prefix.len() + 1, 0)
        );
    });
}

#[test]
fn columns_same_token_reply_invalidates_only_changed_preparation() {
    with_columns_view(240., 89., |code, window, cx, bounds| {
        let token = 42;
        let original = Reply {
            token,
            state: Answer::Styled,
            first: 1,
            total: 2,
            rev: None,
            lines: vec![vec![(0, "x".repeat(4096))], vec![(0, "unchanged".into())]],
        };
        code.lines.sent(token);
        code.reply(original.clone(), cx);
        code.layout(bounds, window, cx);
        let prior = code.prepared(0).expect("indexed original line");
        let unchanged = code.prepared(1).expect("indexed second line");
        assert!(prior.total_rows > 32);
        let wraps = code.wraps.get();

        code.lines.sent(token);
        code.reply(original.clone(), cx);
        code.layout(bounds, window, cx);
        assert!(Rc::ptr_eq(
            &prior,
            &code.prepared(0).expect("identical reply")
        ));
        assert_eq!(code.wraps.get(), wraps);

        let changed = Reply {
            lines: vec![
                vec![(0, "new ".into()), (2, "text".into())],
                original.lines[1].clone(),
            ],
            ..original
        };
        code.lines.sent(token);
        code.reply(changed, cx);
        assert!(code.prepared.borrow().1.peek(&0).is_none());
        let laid = code.layout(bounds, window, cx);
        let rebuilt = code.prepared(0).expect("reindexed line");
        assert!(!Rc::ptr_eq(&prior, &rebuilt));
        assert_eq!(rebuilt.text, "new text");
        assert!(Rc::ptr_eq(
            &unchanged,
            &code.prepared(1).expect("unchanged second line")
        ));
        assert_eq!(code.wraps.get(), wraps + 1);
        let pieces = &laid.rows[0].1.pieces;
        assert_eq!(pieces.len(), 2);
        assert_eq!((pieces[1].start, pieces[1].len, pieces[1].ink), (4, 4, 2));
    });
}

#[test]
fn tabbed_backend_rows_match_original_selection_bytes() {
    with_columns_view(240., 89., |code, _, cx, _| {
        code.lines.engine = true;
        code.set_subject("/fixture/Makefile", 16, false, None, cx);
        code.lines.sent(1);
        code.reply(
            Reply {
                token: 1,
                state: Answer::Styled,
                first: 1,
                total: 2,
                rev: None,
                lines: vec![vec![(0, "all:".into())], vec![(1, "\t@echo ok".into())]],
            },
            cx,
        );
        code.selection_chunks();
        assert!(code.same_selection_source(&["all:\r\n", "\t@echo ok\n"]));
        assert!(!code.same_selection_source(&["all:\n", "        @echo ok\n"]));
    });
}

#[test]
fn selected_code_paints_each_syntax_color() {
    use crate::g2::doc_preview::selection::{ink_tests::painted_inks, input::selected_ink};

    let theme = crate::palette::Theme::default();
    let (mut app, handle) = mount_columns_view(240., 89.);
    handle
        .update(&mut app, |code, window, cx| {
            code.palette.inks[1..].copy_from_slice(&theme.code_inks);
            let text = "fn \"value\"";
            code.set_subject("fixture.rs", text.len() as u64, true, Some(text.into()), cx);
            code.set_active(true, cx);
            code.lines.sent(1);
            code.reply(
                Reply {
                    token: 1,
                    state: Answer::Styled,
                    first: 1,
                    total: 1,
                    rev: None,
                    lines: vec![vec![(1, "fn ".into()), (2, "\"value\"".into())]],
                },
                cx,
            );
            code.select_all_text(window, cx);
        })
        .unwrap();

    let painted = app
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            painted_inks(|| window.draw(cx))
        })
        .unwrap();
    let expected = [theme.code_inks[0], theme.code_inks[1]].map(|ink| selected_ink(ink, &theme));
    assert_ne!(expected[0].h, expected[1].h);
    assert_eq!(painted, expected);
}
