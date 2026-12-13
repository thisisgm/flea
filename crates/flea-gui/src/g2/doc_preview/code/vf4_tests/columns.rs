use super::*;

fn shape_plain(
    code: &CodeView,
    window: &gpui::Window,
    prepared: &Prepared,
    cells: usize,
    row: usize,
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
    shape::shape_row(window, &shaping, prepared, row, 1, false)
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
        let shaped = shape_plain(code, window, &line, 20, 0);
        let piece = shaped.pieces.last().expect("shaped Vietnamese");
        assert_eq!((piece.start, piece.len), (0, 96));

        let line = plain::prepare_window(&[(0, letters), (2, "!".into())], 20, 0, 2);
        let shaped = shape_plain(code, window, &line, 20, 0);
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
        let shaped = shape_plain(code, window, &same_row, 8, 0);
        assert_eq!(shaped.pieces.len(), 2);
        assert_eq!((shaped.pieces[0].start, shaped.pieces[0].len), (0, 63));
        assert_eq!((shaped.pieces[1].start, shaped.pieces[1].len), (tail_at, 4));
        assert_eq!(shaped.pieces[1].run.line().len, 4);

        let next_row = plain::prepare_window(&runs, 1, 0, 2);
        assert_eq!(&next_row.text[next_row.rows[1].clone()], "T");
        let shaped = shape_plain(code, window, &next_row, 1, 1);
        assert_eq!((shaped.pieces[0].start, shaped.pieces[0].len), (tail_at, 1));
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
            total: 1,
            lines: vec![vec![(0, "x".repeat(4096))]],
        };
        code.lines.sent(token);
        code.reply(original.clone(), cx);
        code.layout(bounds, window, cx);
        let prior = code.prepared(0).expect("indexed original line");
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
            lines: vec![vec![(0, "new ".into()), (2, "text".into())]],
            ..original
        };
        code.lines.sent(token);
        code.reply(changed, cx);
        assert!(code.prepared.borrow().1.peek(&0).is_none());
        let laid = code.layout(bounds, window, cx);
        assert_eq!(code.wraps.get(), wraps + 1);
        assert_eq!(code.prepared(0).expect("reindexed line").text, "new text");
        let pieces = &laid.rows[0].1.pieces;
        assert_eq!(pieces.len(), 2);
        assert_eq!((pieces[1].start, pieces[1].len, pieces[1].ink), (4, 4, 2));
    });
}
