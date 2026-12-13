use super::{
    window_tests::{dense_page_text, mount_drag_pages, DRAG_BOXES},
    *,
};
use crate::g2::doc_preview::selection::tests::mounted::run_inset;
use gpui::{ClipboardItem, Entity, Modifiers, MouseButton, MouseUpEvent, VisualTestContext};

const PAGE_END: Position = Position { chunk: 1, byte: 2 };

struct Points {
    start: Point<Pixels>,
    within_first: Point<Pixels>,
    left_of_b: Point<Pixels>,
    right_of_b: Point<Pixels>,
    outside: Point<Pixels>,
}

fn run_release(test: impl FnOnce(Entity<PdfView>, Points, &mut VisualTestContext)) {
    run_inset(
        |_, cx| mounted_pdf(2, cx),
        |view, cx| {
            mount_drag_pages(&view, cx, true);
            let points = view.read_with(cx, |view, _| {
                assert_eq!(view.drawn_pages().count(), 2);
                let at = |index, x, y| {
                    let (_, top, height) = view.drawn_pages().nth(index).expect("drawn page");
                    view.text.frame.origin
                        + point(
                            px(view.surface.width as f32 * x),
                            px((top + height * y) as f32),
                        )
                };
                let outside = view.text.frame.origin - point(px(8.), px(8.));
                assert!(!view.text.frame.contains(&outside));
                assert!(view.displayed_text_page(outside).is_none());
                Points {
                    start: at(0, 0.11, 0.95),
                    within_first: at(0, 0.29, 0.95),
                    left_of_b: at(1, 0.21, 0.15),
                    right_of_b: at(1, 0.29, 0.15),
                    outside,
                }
            });
            test(view, points, cx);
        },
    );
}

fn start_drag(
    view: &Entity<PdfView>,
    points: &Points,
    at: Point<Pixels>,
    cx: &mut VisualTestContext,
) {
    cx.simulate_mouse_down(points.start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        points.within_first,
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    view.read_with(cx, |view, _| {
        assert_eq!(view.text.requested, BTreeSet::from([1]));
        assert_eq!(view.text.replay, Some((at, false)));
    });
}

fn deliver_geometry(view: &Entity<PdfView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let top = view.surface.view_top.to_bits();
            let mut text = dense_page_text(DRAG_BOXES);
            text.text.replace_range(2..3, " ");
            view.text_answered(1, Some(text), cx);
            view.layout_text(view.text.frame, window, cx);
            assert_eq!(view.surface.view_top.to_bits(), top);
            assert!(view.text.requested.is_empty());
            assert!(view.text.pages.contains(1));
        });
    });
}

fn assert_settled(view: &Entity<PdfView>, cx: &mut VisualTestContext) {
    view.read_with(cx, |view, _| {
        assert!(view.text.press.is_none());
        assert!(view.text.replay.is_none());
        assert!(!view.text.selection.dragging());
        assert_eq!(
            view.text.selection.range().expect("settled range").end,
            PAGE_END
        );
    });
}

#[test]
fn r7_pdf_outside_release_keeps_deferred_drag_point() {
    run_release(|view, points, cx| {
        start_drag(&view, &points, points.right_of_b, cx);
        cx.simulate_mouse_up(points.outside, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |view, _| {
            assert_eq!(view.text.replay, Some((points.right_of_b, true)))
        });
        deliver_geometry(&view, cx);
        assert_settled(&view, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert!(clipboard(cx).is_some_and(|text| text.ends_with("AB")));
    });
}

#[test]
fn r7_pdf_outside_release_keeps_deferred_press_point() {
    run_release(|view, points, cx| {
        let press = points.left_of_b;
        cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            points.right_of_b,
            Some(MouseButton::Left),
            Modifiers::none(),
        );
        cx.simulate_mouse_up(points.outside, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |view, _| {
            let press = view.text.press.as_ref().expect("unanswered press");
            assert!(press.released);
            assert_eq!(press.moved, Some(points.right_of_b));
        });
        deliver_geometry(&view, cx);
        assert_settled(&view, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some("B"));
    });
}

#[test]
fn r7_pdf_release_applies_final_point_after_geometry_arrives() {
    run_release(|view, points, cx| {
        start_drag(&view, &points, points.left_of_b, cx);
        deliver_geometry(&view, cx);
        view.read_with(cx, |view, _| {
            assert!(view.text.selection.dragging());
            assert!(view.text.replay.is_none());
            assert_eq!(
                view.text.selection.range().expect("live range").end,
                Position { chunk: 1, byte: 1 }
            );
        });
        let at = points.right_of_b;
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert_settled(&view, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert!(clipboard(cx).is_some_and(|text| text.ends_with("AB")));

        cx.simulate_click(at, Modifiers::none());
        view.read_with(cx, |view, _| assert!(view.text.selection.range().is_none()));
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
        });
        assert_settled(&view, cx);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some("AB"));
    });
}

#[test]
fn r7_pdf_copy_requested_after_release_waits_for_final_point() {
    run_release(|view, points, cx| {
        const SENTINEL: &str = "clipboard before PDF Copy";
        cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(SENTINEL.into())));
        start_drag(&view, &points, points.left_of_b, cx);
        cx.simulate_mouse_up(points.right_of_b, MouseButton::Left, Modifiers::none());
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));
        view.read_with(cx, |view, _| assert!(view.text.selection.waiting()));
        deliver_geometry(&view, cx);
        assert_settled(&view, cx);
        assert!(clipboard(cx).is_some_and(|text| text.ends_with("AB")));
    });
}
