use super::{window_tests::dense_page_text, *};
use gpui::Modifiers;

const SHOWN: usize = 12;
const DESTINATION: usize = 8;

fn point_on_page(view: &PdfView, page: usize, x: f64) -> Point<Pixels> {
    let (_, top, height) = view
        .drawn_pages()
        .find(|&(drawn, _, _)| drawn == page)
        .expect("visible page");
    view.text.frame.origin
        + point(
            px((view.surface.width * x) as f32),
            px((top + height * 0.15) as f32),
        )
}

fn assert_ninth_page_settles(drag: bool) {
    run(
        |_, cx| mounted_pdf(SHOWN, cx),
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.apply(
                        Reply::Sizes {
                            doc: 1,
                            sizes: vec![(400., 16.); SHOWN],
                            read: SHOWN,
                        },
                        cx,
                    );
                    for page in 0..SHOWN {
                        render_stack_page(&mut view.surface, page);
                    }
                    assert_eq!(view.drawn_pages().count(), SHOWN);
                    for page in 0..geometry::PAGES {
                        view.request_text(page);
                        view.text_answered(page, ExtractedText::Text(dense_page_text(2)), cx);
                    }
                    assert_eq!(view.text.pages.len(), geometry::PAGES);
                    assert!(!view.text.pages.contains(DESTINATION));
                });
                redraw(window, cx);
            });
            let (start, target) = view.read_with(cx, |view, _| {
                (
                    point_on_page(view, DESTINATION - 1, 0.11),
                    point_on_page(view, DESTINATION, 0.29),
                )
            });
            if drag {
                drag_points(start, target, cx);
            } else {
                cx.simulate_click(target, Modifiers::none());
            }
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    assert_eq!(view.text.requested, BTreeSet::from([DESTINATION]));
                    view.apply(
                        Reply::Text {
                            doc: 1,
                            page: DESTINATION,
                            text: ExtractedText::Text(dense_page_text(2)),
                        },
                        cx,
                    );
                });
                for _ in 0..3 {
                    redraw(window, cx);
                    let view = view.read(cx);
                    assert!(view.text.pages.contains(DESTINATION));
                    assert!(!view.text.pages.contains(0));
                    assert_eq!(view.text.pages.len(), geometry::PAGES);
                    assert!(view.text.pages.bytes() <= geometry::BYTES);
                    assert!(view.text.requested.is_empty(), "geometry requested again");
                    assert!(view.text.press.is_none() && view.text.replay.is_none());
                    assert!(view.text.selection.engaged());
                    assert!(!view.text.selection.dragging() && !view.text.selection.waiting());
                    assert_eq!(
                        view.text.selection.range().map(|range| range.end),
                        drag.then_some(Position {
                            chunk: DESTINATION,
                            byte: 2,
                        })
                    );
                }
            });
        },
    );
}

fn redraw(window: &mut Window, cx: &mut gpui::App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

#[test]
fn r8_pdf_ninth_visible_page_press_settles_on_first_reply() {
    assert_ninth_page_settles(false);
}

#[test]
fn r8_pdf_ninth_visible_page_drag_settles_on_first_reply() {
    assert_ninth_page_settles(true);
}
