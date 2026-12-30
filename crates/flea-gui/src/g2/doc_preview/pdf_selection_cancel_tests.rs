use super::*;
use crate::window::dispatch::test_shell::open_root;
use std::ops::Range;

const OVERSIZED_BOXES: usize = 65_537;

fn select_first_page(
    view: &Entity<PdfView>,
    points: &Points,
    cx: &mut VisualTestContext,
) -> (Range<Position>, String) {
    drag_points(points.start, points.within_first, cx);
    let range = view.read_with(cx, |view, _| {
        view.text.selection.range().expect("page 0 range")
    });
    assert_eq!((range.start.chunk, range.end.chunk), (0, 0));
    cx.simulate_keystrokes("ctrl-c");
    let copied = clipboard(cx).expect("page 0 text copied");
    assert!(!copied.is_empty());
    seed_clipboard(cx);
    (range, copied)
}

fn shift_click(at: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_click(
        at,
        Modifiers {
            shift: true,
            ..Modifiers::none()
        },
    );
}

fn start_extension(view: &Entity<PdfView>, points: &Points, cx: &mut VisualTestContext) {
    shift_click(points.right_of_b, cx);
    view.read_with(cx, |view, _| {
        let press = view.text.press.as_ref().expect("deferred Shift-click");
        assert_eq!(press.page, 1);
        assert!(press.released);
        assert_eq!(view.text.requested, BTreeSet::from([1]));
    });
}

fn scroll_cancel(view: &Entity<PdfView>, points: &Points, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.surface.scroll_to(0.);
            assert_ne!(
                view.displayed_text_page(points.right_of_b)
                    .map(|(page, _)| page),
                Some(1)
            );
            view.layout_text(view.text.frame, window, cx);
            assert!(view.text.press.is_none());
            assert_eq!(view.text.requested, BTreeSet::from([1]));
        });
    });
}

fn reply_page_one(view: &mut PdfView, boxes: usize, cx: &mut Context<PdfView>) {
    view.apply(
        Reply::Text {
            doc: 1,
            page: 1,
            text: ExtractedText::Text(dense_page_text(boxes)),
        },
        cx,
    );
}

fn assert_surviving_copy(
    view: &Entity<PdfView>,
    (range, copied): (Range<Position>, String),
    cx: &mut VisualTestContext,
) {
    view.read_with(cx, |view, _| {
        assert!(view.text.press.is_none());
        assert!(view.text.requested.is_empty());
        assert_eq!(view.text.selection.range(), Some(range));
    });
    assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));
    cx.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(cx).as_deref(), Some(copied.as_str()));
}

#[test]
fn r9_pdf_scroll_cancelled_shift_click_restores_copy() {
    run_release(|view, points, cx| {
        let selected = select_first_page(&view, &points, cx);
        start_extension(&view, &points, cx);
        scroll_cancel(&view, &points, cx);
        view.update(cx, |view, cx| reply_page_one(view, DRAG_BOXES, cx));
        assert_surviving_copy(&view, selected, cx);
    });
}

#[test]
fn cancelled_failed_reply_allows_queued_copy() {
    cancelled_error_allows_copy(ExtractedText::Failed, true);
}

#[test]
fn cancelled_failed_reply_allows_fresh_copy() {
    cancelled_error_allows_copy(ExtractedText::Failed, false);
}

#[test]
fn cancelled_over_limit_reply_allows_queued_copy() {
    cancelled_error_allows_copy(ExtractedText::OverLimit, true);
}

#[test]
fn cancelled_over_limit_reply_allows_fresh_copy() {
    cancelled_error_allows_copy(ExtractedText::OverLimit, false);
}

fn cancelled_error_allows_copy(text: ExtractedText, queued: bool) {
    run_release(|view, points, cx| {
        let (range, copied) = select_first_page(&view, &points, cx);
        view.read_with(cx, |view, _| {
            assert!(!view.text.selection.chunks.contains_key(&1));
        });
        start_extension(&view, &points, cx);
        scroll_cancel(&view, &points, cx);
        if queued {
            cx.simulate_keystrokes("ctrl-c");
        }
        assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));

        let mut app = cx.cx.clone();
        let (shell, mut footer_cx) = open_root(&mut app, "omarchy");
        footer_cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.selection_footer.mount(window, cx);
                view.apply(
                    Reply::Text {
                        doc: 1,
                        page: 1,
                        text,
                    },
                    cx,
                );
            });
        });
        view.read_with(cx, |view, _| {
            assert!(view.text.requested.is_empty());
            assert!(view.text.copy_limited.is_none());
            assert!(!view.text.selection.waiting());
            assert_eq!(view.text.selection.range(), Some(range));
        });
        if !queued {
            assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));
            cx.simulate_keystrokes("ctrl-c");
        }
        assert_eq!(clipboard(cx).as_deref(), Some(copied.as_str()));
        footer_cx.run_until_parked();
        shell.update(&mut footer_cx, |shell, cx| {
            assert!(shell
                .footer(cx)
                .read(cx)
                .message_line()
                .read(cx)
                .drawn()
                .primary
                .is_empty());
            shell.stop_for_app_quit();
        });
    });
}

#[test]
fn active_press_failed_reply_blocks_copy() {
    active_error_blocks_copy(
        begin_active_press,
        ExtractedText::Failed,
        CopyLimit::Unreadable,
    );
}

#[test]
fn active_press_over_limit_reply_blocks_copy() {
    active_error_blocks_copy(
        begin_active_press,
        ExtractedText::OverLimit,
        CopyLimit::Bytes,
    );
}

#[test]
fn active_replay_failed_reply_blocks_copy() {
    active_error_blocks_copy(
        begin_active_replay,
        ExtractedText::Failed,
        CopyLimit::Unreadable,
    );
}

#[test]
fn active_replay_over_limit_reply_blocks_copy() {
    active_error_blocks_copy(
        begin_active_replay,
        ExtractedText::OverLimit,
        CopyLimit::Bytes,
    );
}

fn begin_active_press(view: &Entity<PdfView>, points: &Points, cx: &mut VisualTestContext) {
    select_first_page(view, points, cx);
    start_extension(view, points, cx);
    view.read_with(cx, |view, _| assert!(view.text.replay.is_none()));
}

fn begin_active_replay(view: &Entity<PdfView>, points: &Points, cx: &mut VisualTestContext) {
    start_drag(view, points, points.right_of_b, cx);
    view.read_with(cx, |view, _| {
        assert!(view.text.press.is_none());
        assert!(view.text.selection.dragging());
    });
}

fn active_error_blocks_copy(
    begin: impl FnOnce(&Entity<PdfView>, &Points, &mut VisualTestContext),
    text: ExtractedText,
    limit: CopyLimit,
) {
    run_release(|view, points, cx| {
        begin(&view, &points, cx);
        view.read_with(cx, |view, _| {
            let range = view.text.selection.range().expect("page 0 range");
            assert_eq!((range.start.chunk, range.end.chunk), (0, 0));
            assert!(!view.text.selection.chunks.contains_key(&1));
            assert!(view.text.copy_limited.is_none());
        });
        seed_clipboard(cx);

        let mut app = cx.cx.clone();
        let (shell, mut footer_cx) = open_root(&mut app, "omarchy");
        let footer = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            shell.update(cx, |shell, cx| {
                shell
                    .footer(cx)
                    .read(cx)
                    .message_line()
                    .read(cx)
                    .drawn()
                    .primary
                    .to_string()
            })
        };
        assert!(footer(&mut footer_cx).is_empty());
        let message = shell.read_with(&footer_cx, |shell, _| {
            let catalog = &shell.locale.catalog;
            match limit {
                CopyLimit::Unreadable => catalog.tr("document.pdf_unreadable"),
                CopyLimit::Bytes => catalog.tr_args("document.pdf_copy_bytes_limit", &["8"]),
                CopyLimit::Pages => unreachable!("not an extraction reply limit"),
            }
        });
        footer_cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.selection_footer.mount(window, cx);
                view.apply(
                    Reply::Text {
                        doc: 1,
                        page: 1,
                        text,
                    },
                    cx,
                );
            });
        });
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.text.copy_limited,
                Some(limit),
                "active page failure blocks copy"
            );
        });
        assert_eq!(footer(&mut footer_cx), message);
        cx.simulate_keystrokes("ctrl-c");
        assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));
        assert_eq!(footer(&mut footer_cx), message);
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |view, _| assert!(view.text.copy_limited.is_none()));
        assert!(footer(&mut footer_cx).is_empty());
        shell.update(&mut footer_cx, |shell, _| shell.stop_for_app_quit());
    });
}

#[test]
fn r9_pdf_oversized_shift_click_reply_restores_copy_and_drops_queued_copy() {
    for queued in [false, true] {
        run_release(|view, points, cx| {
            let selected = select_first_page(&view, &points, cx);
            start_extension(&view, &points, cx);
            if queued {
                cx.simulate_keystrokes("ctrl-c");
                assert_eq!(clipboard(cx).as_deref(), Some(SENTINEL));
            }
            view.update(cx, |view, cx| {
                reply_page_one(view, OVERSIZED_BOXES, cx);
                assert!(view.text.oversized_geometry.contains(&1));
            });
            assert_surviving_copy(&view, selected, cx);
        });
    }
}

#[test]
fn r9_pdf_shift_click_on_known_oversized_page_restores_copy() {
    run_release(|view, points, cx| {
        cx.simulate_click(points.right_of_b, Modifiers::none());
        view.update(cx, |view, cx| {
            assert_eq!(view.text.requested, BTreeSet::from([1]));
            reply_page_one(view, OVERSIZED_BOXES, cx);
            assert!(view.text.oversized_geometry.contains(&1));
        });
        let selected = select_first_page(&view, &points, cx);
        shift_click(points.right_of_b, cx);
        view.read_with(cx, |view, _| {
            assert!(view.text.oversized_geometry.contains(&1));
        });
        assert_surviving_copy(&view, selected, cx);
    });
}
