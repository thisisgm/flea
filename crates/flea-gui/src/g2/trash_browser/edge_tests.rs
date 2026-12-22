//! The cursor row's edge in a real window: the quad the paint site draws, never the getter that names its ink.
use super::board::Board;
use super::tests::{ink, opened, row};
use crate::list::bench::real_cx;
use gpui::AppContext;

#[test]
fn the_cursor_edge_paints_in_the_accent_frame() {
    let mut cx = real_cx();
    let (window, _) = opened(&mut cx, &[row("a.txt", None)]);
    let ink = ink();
    let (bounds, colour, scale) = cx
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let mut edges: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.bounds.size.width.as_f32() == Board::default().edge * scale
                        && quad.bounds.size.height.as_f32() == Board::default().row_h * scale
                })
                .map(|quad| (quad.bounds, quad.background.as_solid()))
                .collect();
            assert_eq!(edges.len(), 1, "the cursor row paints one edge quad");
            let (bounds, colour) = edges.pop().unwrap();
            (bounds, colour, scale)
        })
        .expect("the pane window is open");
    assert_eq!(
        (bounds.origin.x.as_f32(), bounds.origin.y.as_f32()),
        (0., Board::default().top() * scale),
        "the edge quad sits on the cursor row's left beneath the header"
    );
    assert_eq!(
        colour,
        Some(ink.controls.focus),
        "the cursor edge paints in the accent frame"
    );
    assert_ne!(colour, Some(ink.accent), "the edge is not the accent");
    assert!(
        flea::theme::ratio(
            crate::palette::color(ink.controls.focus),
            crate::palette::color(ink.background)
        ) >= 3.5
    );
}

#[test]
fn ey380_the_trash_rows_strip_and_header_follow_the_text_size() {
    let mut cx = real_cx();
    cx.update(|cx| cx.set_global(crate::list::Typeface::omarchy_default().at_base(20)));
    let (window, _) = opened(&mut cx, &[row("a.txt", None)]);
    let edges = cx
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(ink().controls.focus))
                .map(|quad| {
                    (
                        quad.bounds.origin.y.as_f32() / scale,
                        quad.bounds.size.width.as_f32() / scale,
                        quad.bounds.size.height.as_f32() / scale,
                    )
                })
                .collect::<Vec<_>>()
        })
        .expect("the pane window is open");
    assert_eq!(
        edges,
        vec![(86., 2., 42.)],
        "the cursor edge spans a 42 row under two 43 px bands"
    );
}

#[test]
fn the_trash_board_at_text_size_14_keeps_the_boards_numbers() {
    let b = Board::default();
    assert_eq!(
        [
            b.strip_h,
            b.pad_x,
            b.gap,
            b.cbtn_w,
            b.cbtn_glyph,
            b.button_h,
            b.button_pad
        ],
        [30., 14., 9., 24., 16., 23., 9.],
        "the strip, its back slot and Empty Trash"
    );
    assert_eq!(
        [b.header_h, b.slot, b.location_w, b.deleted_w],
        [30., 19., 210., 135.],
        "the column header"
    );
    assert_eq!(
        [b.row_h, b.glyph, b.edge, b.menu_drop],
        [31., 19., 2., 3.],
        "the rows and the menu's drop"
    );
}

#[test]
fn adv_trash_text_size_keeps_the_full_pane_height_when_the_headers_grow() {
    let mut cx = real_cx();
    let (window, _) = opened(&mut cx, &[row("a.txt", None)]);
    window
        .update(&mut cx, |pane, _, cx| {
            pane.set_face(&crate::list::Typeface::omarchy_default().at_base(20), cx);
            assert_eq!(pane.view().height, 560., "646 minus two 43 px bands");
            pane.set_face(&crate::list::Typeface::omarchy_default(), cx);
            pane.resize(908., 63., cx);
            pane.set_face(&crate::list::Typeface::omarchy_default().at_base(20), cx);
            assert_eq!(pane.view().height, 0.);
            pane.set_face(&crate::list::Typeface::omarchy_default(), cx);
            assert_eq!(
                pane.view().height,
                3.,
                "a clamped viewport retains its original pane height"
            );
        })
        .unwrap();
}

#[test]
fn adv_trash_text_size_draws_only_a_complete_viewport() {
    use super::tests::{answer, open, sent};
    let mut cx = real_cx();
    let (window, calls) = open(&mut cx);
    window
        .update(&mut cx, |pane, window, cx| {
            window.set_rem_size(gpui::px(20.));
            pane.set_face(&crate::list::Typeface::omarchy_default().at_base(20), cx);
            pane.resize(908., 646., cx);
            pane.open("", cx);
        })
        .unwrap();
    let fields = |start: usize, count: usize| {
        let rows = (start..start + count)
            .map(|i| row(&format!("item-{i}.txt"), None))
            .collect::<Vec<_>>();
        format!(
            r#", "total":1000,"start":{start},"present":[],"rows":[{}]"#,
            rows.join(",")
        )
    };
    // The backend answers a window with exactly the rows it was asked for.
    let requested = |calls: &_| {
        let request = sent(calls)
            .into_iter()
            .rev()
            .find(|s| s.contains(r#""op":"window""#))
            .unwrap();
        let request = flea::jsondoc::parse(&request).unwrap();
        let number = |key| request.get(key).unwrap().as_f64().unwrap() as usize;
        (number("start"), number("count"))
    };
    let count = window
        .update(&mut cx, |pane, _, _| pane.view().window_rows())
        .unwrap();
    answer(&mut cx, window, &calls, "list", &fields(0, count));
    answer(
        &mut cx,
        window,
        &calls,
        "summary",
        r#", "bytes":0,"partial":false"#,
    );
    window
        .update(&mut cx, |pane, _, cx| pane.wheel(4200., cx))
        .unwrap();
    let (start, count) = requested(&calls);
    answer(&mut cx, window, &calls, "window", &fields(start, count));
    window
        .update(&mut cx, |pane, window, cx| {
            window.set_rem_size(gpui::px(14.));
            pane.set_face(&crate::list::Typeface::omarchy_default(), cx);
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    // The held margin covers the smaller pitch's viewport, so the new pitch draws at once and whole.
    window
        .update(&mut cx, |pane, _, _| {
            assert!(pane.view().covers_viewport());
            let paint = pane.paint.borrow();
            assert_eq!((paint.board.row_h, paint.scroll_y), (31., 3100.));
            let end = ((paint.scroll_y + pane.view().height) / paint.board.row_h).ceil() as usize;
            assert!((100..end).all(|i| paint.line(i).is_some()));
        })
        .unwrap();
}

#[test]
fn compact_trash_actions_accept_both_edge_rows() {
    use super::tests::sent;
    use gpui::{point, px, Modifiers, VisualTestContext};

    for body in [9, 10, 12, 14] {
        for bottom in [false, true] {
            for id in ["trash-restore", "trash-empty"] {
                let mut cx = real_cx();
                let (window, calls) = opened(&mut cx, &[row("a.txt", None)]);
                window
                    .update(&mut cx, |pane, window, cx| {
                        window.set_rem_size(px(body as f32));
                        pane.set_face(&crate::list::Typeface::omarchy_default().at_base(body), cx);
                        pane.click_row(0, false, cx);
                    })
                    .unwrap();
                cx.update_window(window.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .unwrap();
                let mut visual = VisualTestContext::from_window(window.into(), &cx);
                let strip_bottom = visual.debug_bounds("trash-header").unwrap().top();
                let target = visual.debug_bounds(id).unwrap();
                assert!(target.top() >= px(0.) && target.bottom() <= strip_bottom);
                assert!(target.left() >= px(0.) && target.right() <= px(908.));
                assert!(
                    target.size.width >= px(24.) && target.size.height >= px(24.),
                    "{body} {id} {target:?}"
                );
                let y = if bottom {
                    target.bottom() - px(1.)
                } else {
                    target.top()
                };
                visual.simulate_click(point(target.center().x, y), Modifiers::none());
                if id == "trash-restore" {
                    assert_eq!(
                        sent(&calls)
                            .iter()
                            .filter(|line| line.contains(r#""op":"restore""#))
                            .count(),
                        1,
                        "{body} {bottom}"
                    );
                } else {
                    assert_eq!(
                        sent(&calls)
                            .iter()
                            .filter(|line| line.contains(r#""emptyTrash":true"#))
                            .count(),
                        1,
                        "{body} {bottom}"
                    );
                }
            }
        }
    }
}
