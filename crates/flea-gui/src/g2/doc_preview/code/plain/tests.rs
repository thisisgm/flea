use super::*;

#[test]
fn columns_review_wraps_at_words_and_keeps_the_blank_row() {
    let body = "Review spacing and contrast in every layout.";
    for cells in [26, 41] {
        let line = prepare_window(&[(0, body.into())], cells, 0, 3);
        assert_eq!(line.rows.len(), 2);
        assert!(!line.cut);
        assert!(line.text[line.rows[0].clone()].ends_with(' '));
        assert!(line.text[line.rows[1].clone()].ends_with("layout."));
    }
    let blank = prepare_window(&[], 26, 0, 3);
    assert_eq!(blank.rows.len(), 1);
    assert_eq!(blank.rows[0], 0..0);
}

#[test]
fn columns_plain_wrap_preserves_graphemes_and_tab_stops_across_runs() {
    let line = prepare_window(&[(0, "ae\u{301}\u{754c}bc".into())], 2, 0, 3);
    assert_eq!(&line.text[line.rows[0].clone()], "ae\u{301}");
    assert_eq!(&line.text[line.rows[1].clone()], "\u{754c}");
    assert_eq!(&line.text[line.rows[2].clone()], "bc");
    assert!(!line.cut);
    assert_eq!(ellipsis_end("e\u{301}\u{754c}", 3), "e\u{301}".len());
    let line = prepare_window(&[(0, "a".into()), (2, "\tb".into())], 8, 0, 2);
    assert_eq!(line.text, "a       b");
    assert_eq!(line.rows, [0..8, 8..9]);
    assert_eq!(line.pieces, [(0, 0), (2, 1)]);
}

#[test]
fn columns_plain_wrap_bounds_long_input_and_reserves_the_last_cell_only_on_overflow() {
    let mut runs = [(0, "x".repeat(100_000))];
    let line = prepare_window(&runs, 10, 0, 2);
    assert_eq!(line.total_rows, 10_000);
    assert_eq!(line.rows, [0..10, 10..20]);
    assert!(line.cut);
    assert_eq!(line.text.len(), 20);
    assert_eq!(line.text.capacity(), 20);
    assert_eq!(ellipsis_end(&line.text[line.rows[1].clone()], 10), 9);
    assert!(!prepare_window(&[(0, "x".repeat(20))], 10, 0, 2).cut);

    runs[0].1.push_str("tail");
    let tail = prepare_window(&runs, 10, 9_999, 2);
    assert_eq!(tail.total_rows, 10_001);
    assert_eq!(tail.row_offset, 9_999);
    assert_eq!(tail.byte_offset, 99_990);
    assert_eq!(tail.text, "xxxxxxxxxxtail");
    assert_eq!(tail.rows, [0..10, 10..14]);
    assert!(!tail.cut);
}

#[test]
fn columns_scroll_work_is_linear_across_a_mebibyte_line() {
    const CELLS: usize = 64;
    const WINDOW: usize = 8;
    const BYTES: usize = 1024 * 1024;
    let runs = [(0, "x".repeat(BYTES))];
    source::take_bytes();
    let index = Rc::new(WrapIndex::new(&runs, CELLS));
    assert_eq!(source::take_bytes(), BYTES);
    assert_eq!(index.total_rows, BYTES / CELLS);
    assert_eq!(index.checkpoints.len(), index.total_rows / CHECKPOINT_ROWS);

    let starts = (0..index.total_rows).step_by(WINDOW / 2);
    let mut total = BYTES;
    for start in starts.clone().chain(starts.rev()) {
        let line = index.window(&runs, CELLS, start, WINDOW);
        assert_eq!(line.total_rows, index.total_rows);
        assert_eq!(line.byte_offset, start * CELLS);
        assert_eq!(line.rows.len(), WINDOW.min(index.total_rows - start));
        let work = source::take_bytes();
        assert!(
            work < 4 * (CHECKPOINT_ROWS + WINDOW) * CELLS,
            "{start}: {work}"
        );
        total += work;
    }
    assert!(
        total < 32 * BYTES,
        "{total} bytes scanned for {BYTES} input bytes"
    );
}

#[test]
fn columns_window_clips_an_oversized_grapheme_at_a_utf8_boundary() {
    let cluster = format!("\u{2764}{}\u{200d}\u{1f525}", "\u{301}".repeat(50_000));
    let tail_at = cluster.len();
    let runs = [(0, cluster.clone()), (2, String::from("bc"))];
    source::take_bytes();
    let line = prepare_window(&runs, 1, 0, 2);
    assert!(source::take_bytes() < 3 * tail_at);
    assert_eq!(line.total_rows, 3);
    assert!(line.text.len() < 2 * MIN_ROW_BYTES);
    let end = cluster.floor_char_boundary(MIN_ROW_BYTES);
    assert_eq!(&line.text[line.rows[0].clone()], &cluster[..end]);
    assert_eq!(&line.text[line.rows[1].clone()], "b");
    assert_eq!(line.row_byte_offset(1) + line.rows[1].start, tail_at);
}
