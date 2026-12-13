use super::*;
use crate::g2::doc_preview::csv::{TableFace, TablePalette};
use crate::g2::doc_preview::selection::tests::mounted::{
    clipboard, drag_points, endpoints, file, run, run_inset,
};

fn table_view(look: bool) -> CsvView {
    let ink = crate::palette::Theme::default().foreground;
    CsvView::new(
        look,
        TableFace {
            font: gpui::font("monospace"),
            caption: px(12.),
            line: 16.,
            row_padding_x: 6.,
            hairline: 1.,
        },
        TablePalette {
            foreground: ink,
            bright: ink,
            muted: ink,
        },
    )
}

#[test]
fn csv_drag_copy_all_and_sheet_change_use_tsv_bytes() {
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("Sheet.tsv", "Name\tCount\nalpha\t12\nbeta\t34\n", cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34")
            );
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tCount\nalpha\t12\nbeta\t34\n")
            );
            cx.simulate_keystrokes("escape");
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
            drag_points(start, end, cx);
            view.update(cx, |view, cx| view.set_text("Other.tsv", "different\n", cx));
            view.read_with(cx, |view, _| assert!(view.selection.range().is_none()));
        },
    );
}

#[test]
fn r2_csv_copies_full_elided_ascii_and_multibyte_cells() {
    for value in ["long-cell".repeat(80), "\u{e9}\u{4e2d}".repeat(200)] {
        run(
            |_, cx| {
                let mut view = table_view(false);
                view.set_text("wide.csv", &format!("Name,Other\n{value},last\n"), cx);
                view
            },
            |view, cx| {
                let (start, end) = view.read_with(cx, |view, _| {
                    let span = view
                        .selection
                        .spans
                        .iter()
                        .find(|span| span.chunk == 1 && span.start == 0)
                        .expect("first body cell");
                    assert_eq!(span.end_byte, Some(value.len()));
                    assert!(span.len < value.len());
                    let y = span.bounds.center().y;
                    (point(span.bounds.left(), y), point(span.bounds.right(), y))
                });
                drag_points(start, end, cx);
                cx.simulate_keystrokes("ctrl-c");
                assert_eq!(clipboard(cx).as_deref(), Some(value.as_str()));
            },
        );
    }
}

#[test]
fn r2_csv_tsv_quotes_tabs_newlines_carriage_returns_and_quotes() {
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("sample.csv", "Name,Other\n\"a\tb\nc\"\"d\",end\n", cx);
            view
        },
        |view, cx| {
            let (start, end) = view.read_with(cx, |view, _| endpoints(&view.selection));
            drag_points(start, end, cx);
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            assert_eq!(
                clipboard(cx).as_deref(),
                Some("Name\tOther\n\"a\tb\nc\"\"d\"\tend\n")
            );
        },
    );
    let chunk = Chunk::table(&["a\rb".into()]);
    let mut out = String::new();
    assert_eq!(chunk.append_selected(&mut out, 0..3, true), Some(()));
    assert_eq!(out, "\"a\rb\"");
}

#[test]
fn r2_large_csv_copies_available_rows_and_reports_the_byte_limit() {
    let (source, path) = file(b"Name,Other\nalpha,1\n");
    source.set_len(BYTE_GATE + 1).expect("sparse large CSV");
    run(
        |_, cx| {
            let mut view = table_view(true);
            view.set_text("large.csv", "Name,Other\nalpha,1\n", cx);
            view.path = path.clone();
            view
        },
        |view, cx| {
            view.update(cx, |view, _| view.feed.records = 4);
            let (start, _) = view.read_with(cx, |view, _| endpoints(&view.selection));
            cx.simulate_click(start, gpui::Modifiers::none());
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            cx.run_until_parked();
            assert_eq!(clipboard(cx).as_deref(), Some("Name\tOther\nalpha\t1\n"));
            view.read_with(cx, |view, _| {
                assert!(!view.selection.contiguous);
            });
        },
    );
}

#[test]
fn r2_idle_csv_mouse_down_out_emits_no_notification() {
    run_inset(
        |_, _| table_view(true),
        |view, cx| {
            crate::g2::doc_preview::selection::tests::mounted::assert_idle_click_silent(&view, cx);
        },
    );
}

#[test]
fn r3_csv_copies_one_cell_raw_and_quotes_a_range_crossing_cells() {
    let chunk = Chunk::table(&["a\tb\"c".into(), "end".into()]);
    let mut copied = String::new();
    assert_eq!(chunk.append_selected(&mut copied, 1..4, false), Some(()));
    assert_eq!(copied, "\tb\"");
    copied.clear();
    assert_eq!(chunk.append_selected(&mut copied, 1..9, false), Some(()));
    assert_eq!(copied, "\"\tb\"\"c\"\tend");
}
