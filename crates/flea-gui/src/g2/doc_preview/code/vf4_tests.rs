mod columns;

use super::*;
use gpui::px;

pub(super) fn view(numbered: bool) -> CodeView {
    let ink = crate::palette::Theme::default().foreground;
    let mut view = CodeView::new(
        "look",
        Typeface {
            font: gpui::font("JetBrains Mono"),
            body: px(12.),
            caption: px(12.),
        },
        Palette {
            foreground: ink,
            muted: ink,
            muted_frame: ink,
            gutter: ink,
            inks: [ink; 7],
        },
        Metrics {
            inset: 10.,
            top: 11.,
            right: 10.,
            row: 17.,
            gap: 10.,
            state_mark: 16.,
        },
        (SharedString::from("file-text"), &[]),
    );
    view.numbered = numbered;
    view
}

#[test]
fn visual_geometry_plain_text_uses_its_inset_without_a_gutter() {
    let advance = px(7.2);
    assert_eq!(view(false).text_left(advance), 10.);
    assert_eq!(view(false).gutter_right(advance), 10.);
    // A numbered view keeps the same two-cell lead past its gutter, up to the final whole-pixel rounding.
    let numbered = view(true);
    let lead = numbered.text_left(advance) - numbered.gutter_right(advance);
    assert!((lead - 2. * 7.2).abs() <= 0.5, "{lead}");
}

#[test]
fn code_rows_keep_the_board_pitch_and_fit_taller_glyphs() {
    use gpui::{AppContext, HeadlessAppContext, TextRenderingMode};
    use std::{borrow::Cow, sync::Arc};

    for body in [14., 28.] {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        app.update(|cx| {
            cx.set_reduce_motion(true);
            cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
            cx.text_system()
                .add_fonts(vec![Cow::Borrowed(
                    include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
                )])
                .unwrap();
        });
        let handle = app
            .open_window(gpui::size(px(900.), px(600.)), |window, cx| {
                window.set_scale_factor(1.);
                window.set_rem_size(px(14.));
                cx.new(|cx| {
                    let mut code = view(true);
                    code.typeface.body = px(body);
                    code.metrics.row = 20.;
                    let text = "fn main() {}\n".to_string();
                    code.set_subject("fixture.rs", text.len() as u64, true, Some(text), cx);
                    code.set_active(true, cx);
                    code
                })
            })
            .unwrap();
        app.run_until_parked();
        app.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let (actual, measured) = handle
            .update(&mut app, |code, window, _| {
                assert!(
                    code.advance.is_some(),
                    "actual layout measured the body font"
                );
                assert!(code.frame.1 > 0., "actual layout used a nonempty viewport");
                let run = shape::glyphs(window, "0", &code.typeface.font, code.typeface.body);
                (
                    code.metrics.row,
                    f32::from(run.line().ascent + run.line().descent).ceil(),
                )
            })
            .unwrap();
        if body == 14. {
            assert!(
                measured < 20.,
                "the tracked font exposes the short-pitch regression"
            );
            assert_eq!(actual, 20., "the HIG row pitch survives actual font layout");
        } else {
            assert!(
                measured > 20.,
                "the tall-font control exercises measured fitting"
            );
            assert!(
                actual >= measured,
                "a board minimum must not clip taller glyphs"
            );
        }
    }
}

fn mount_columns_view(
    width: f32,
    height: f32,
) -> (gpui::HeadlessAppContext, gpui::WindowHandle<CodeView>) {
    use gpui::{size, AppContext, HeadlessAppContext};
    use std::{borrow::Cow, sync::Arc};

    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let handle = app
        .open_window(size(px(width), px(height)), |_, cx| {
            cx.new(|_| {
                let mut code = view(false);
                code.slot = "column";
                code.wrap = true;
                code
            })
        })
        .unwrap();
    (app, handle)
}

fn with_columns_view(
    width: f32,
    height: f32,
    test: impl FnOnce(&mut CodeView, &mut gpui::Window, &mut Context<CodeView>, gpui::Bounds<Pixels>),
) {
    use gpui::{point, size, Bounds};

    let (mut app, handle) = mount_columns_view(width, height);
    handle
        .update(&mut app, |code, window, cx| {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
            test(code, window, cx, bounds);
        })
        .unwrap();
}

fn open_paragraph(code: &mut CodeView, text: String, cx: &mut Context<CodeView>) {
    code.set_subject("paragraph.txt", text.len() as u64, true, Some(text), cx);
    code.set_active(true, cx);
}

#[test]
fn columns_scroll_shapes_paragraph_tail_before_the_next_line() {
    with_columns_view(240., 89., |code, window, cx, bounds| {
        code.layout(bounds, window, cx);
        let cells = code.text_cells(code.advance.expect("mounted font advance"));
        let row = code.metrics.row;
        let marker = "TAIL-MARKER";
        let marker_at = cells * 16;
        let text = format!(
            "{}{marker}\n{}",
            "x".repeat(marker_at),
            "y".repeat(cells * 8)
        );
        open_paragraph(code, text, cx);
        let first = code.layout(bounds, window, cx);
        assert_eq!(first.rows.len(), 4);
        assert!(first.rows.iter().all(|(_, shaped, _)| shaped.line == 0));

        code.scroll_by(row / 2., cx);
        let partial = code.layout(bounds, window, cx);
        assert_eq!(partial.rows.len(), 5);
        code.scroll_by(-row / 2., cx);
        for start in [4, 8, 12] {
            code.scroll_by(row * 4., cx);
            let frame = code.layout(bounds, window, cx);
            assert_eq!(frame.rows[0].1.pieces[0].start, cells * start);
        }
        code.scroll_by(row * 4., cx);
        let tail = code.layout(bounds, window, cx);
        assert_eq!(code.top, 0);
        assert_eq!(code.offset, row * 16.);
        let (_, shaped, _) = &tail.rows[0];
        assert_eq!((shaped.line, shaped.row), (0, 16));
        let piece = &shaped.pieces[0];
        let prepared = code.prepared(0).expect("paragraph window");
        assert!(prepared.covers(16..17));
        assert_eq!(piece.start, marker_at);
        let start = piece.start - prepared.byte_offset;
        assert_eq!(&prepared.text[start..start + piece.len], marker);
        assert_eq!(piece.run.line().len, marker.len());

        code.scroll_by(row, cx);
        let next = code.layout(bounds, window, cx);
        assert_eq!(code.top, 1);
        assert_eq!(next.rows[0].1.line, 1);
        assert_eq!(code.wraps.get(), 2, "exactly one index per line");
    });
}

#[test]
fn columns_tail_metrics_include_rows_outside_the_prepared_window() {
    with_columns_view(240., 45., |code, window, cx, bounds| {
        code.layout(bounds, window, cx);
        let cells = code.text_cells(code.advance.expect("mounted font advance"));
        open_paragraph(code, "x".repeat(cells * 80), cx);
        code.layout(bounds, window, cx);
        code.scroll_by(code.metrics.row * 80., cx);
        let tail = code.layout(bounds, window, cx);
        assert_eq!(tail.rows.len(), 2);
        assert!(code.prepared(0).expect("tail window").row_offset > 0);
        let (y, height, content) = code.viewport_metrics();
        assert_eq!(content, code.rows_of(0) as f32 * code.metrics.row);
        let max_y = (content - height).max(0.);
        assert!(y <= max_y);
        assert_eq!(y, max_y);
    });
}

#[test]
fn widening_columns_reflows_and_paints_a_deeply_scrolled_paragraph() {
    with_columns_view(120., 45., |code, window, cx, bounds| {
        code.layout(bounds, window, cx);
        let cells = code.text_cells(code.advance.expect("mounted font advance"));
        open_paragraph(code, "x".repeat(cells * 40), cx);
        code.layout(bounds, window, cx);
        code.scroll_by(code.metrics.row * 38., cx);
        let narrow = code.layout(bounds, window, cx);
        assert_eq!(narrow.rows.len(), 2);
        let before = code.offset;
        let wider = gpui::Bounds::new(bounds.origin, gpui::size(px(480.), bounds.size.height));
        let wide = code.layout(wider, window, cx);
        assert_eq!(wide.rows.len(), 2);
        assert!(wide.rows.iter().all(|(_, row, _)| row.pieces[0].len > 0));
        assert!(code.offset < before);
        assert_eq!(
            code.offset,
            code.rows_of(0) as f32 * code.metrics.row - code.frame.1
        );
    });
}

#[test]
fn columns_windows_match_full_wrap_across_run_and_tab_boundaries() {
    use crate::row::unit_cells;
    use unicode_segmentation::UnicodeSegmentation;

    let samples = [
        &["one lo", "ng word", " before ", "a\tb", "\tc "][..],
        &["\u{754c}w ", "e", "\u{301}", " \t", "\u{300} ", "\u{754c}"][..],
        &[
            "\u{1f1e6}",
            "\u{1f1e7}",
            "\u{1f1e8}",
            "\u{1f1e9}",
            "\u{1f1ea}",
        ][..],
        &[
            "\u{1f469}",
            "\u{200d}",
            "\u{1f4bb} ",
            "\u{0915}\u{094d}",
            "\u{0937}",
        ][..],
    ];
    for sample in samples {
        // Repeat past a checkpoint, including rows that start inside a tab fill or cross a run.
        let raw: Vec<_> = (0..4)
            .flat_map(|_| sample.iter().map(|&text| (0, text)))
            .collect();
        let runs: Vec<_> = raw
            .iter()
            .map(|&(role, text)| (role, text.to_owned()))
            .collect();
        let (expanded, _) = shape::expand(&raw);
        for cells in 1..=12 {
            let mut rest = expanded.as_str();
            let mut expected = Vec::new();
            while !rest.is_empty() {
                let (mut used, mut space) = (0, None);
                let mut end = rest.len();
                for (at, unit) in rest.grapheme_indices(true) {
                    used += unit_cells(unit);
                    if unit == " " {
                        space = Some(at + 1);
                    }
                    if used > cells {
                        end = space.unwrap_or(if at == 0 { unit.len() } else { at });
                        break;
                    }
                }
                expected.push(&rest[..end]);
                rest = &rest[end..];
            }
            for (start, pair) in expected.chunks(2).enumerate() {
                let line = plain::prepare_window(&runs, cells, start * 2, 2);
                assert_eq!(line.total_rows, expected.len(), "{sample:?}, {cells}");
                assert_eq!(line.text, pair.concat(), "{sample:?}, {cells}, {start}");
                for (row, want) in line.rows.iter().zip(pair) {
                    assert_eq!(&line.text[row.clone()], *want);
                }
            }
        }
    }
}
