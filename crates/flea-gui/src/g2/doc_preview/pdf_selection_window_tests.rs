use super::*;
use gpui::{Entity, VisualTestContext};

pub(super) const DRAG_BOXES: usize = 40_000;

pub(super) fn mount_drag_pages(view: &Entity<PdfView>, cx: &mut VisualTestContext, defer: bool) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let surface = &mut view.surface;
            surface.scroll_to(surface.layout.tops[1] - 50.);
            for page in 0..2 {
                render_stack_page(surface, page);
            }
            view.request_text(0);
            view.text_answered(0, ExtractedText::Text(dense_page_text(DRAG_BOXES)), cx);
            if defer {
                view.request_text(1);
                view.text_answered(1, ExtractedText::Text(dense_page_text(DRAG_BOXES)), cx);
                assert_eq!(view.text.deferred_geometry, BTreeSet::from([1]));
            }
        });
        window.refresh();
        window.draw(cx);
    });
}

pub(super) fn render_stack_page(
    surface: &mut crate::g2::doc_preview::surface::Surface,
    page: usize,
) {
    surface.reply(
        Reply::Rendered {
            doc: 1,
            page,
            width: surface.render_width,
            image: Arc::new(crate::image_frame::still(image::RgbaImage::new(4, 4))),
            took: Duration::ZERO,
        },
        0,
    );
}

#[test]
fn r3_pdf_drawn_geometry_refresh_covers_all_six_slots() {
    const COUNT: usize = geometry::PAGES + 4;
    run(
        |_, cx| mounted_pdf(COUNT, cx),
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.surface.set_frame(100., 550., 1., 9.);
                    for page in 0..6 {
                        render_stack_page(&mut view.surface, page);
                    }
                    assert_eq!(view.drawn_pages().count(), 6);
                    view.select_all_text(window, cx);
                    for page in 0..COUNT {
                        view.text_answered(
                            page,
                            ExtractedText::Text(page_text("page".into(), 1)),
                            cx,
                        );
                    }
                    assert!(view
                        .drawn_pages()
                        .all(|(page, _, _)| view.text.pages.contains(page)));

                    view.surface.scroll_to(view.surface.layout.tops[3]);
                    for page in 3..9 {
                        render_stack_page(&mut view.surface, page);
                    }
                    view.layout_text(view.text.frame, window, cx);
                    assert_eq!(
                        view.text.requested.iter().copied().collect::<Vec<_>>(),
                        [6, 7, 8]
                    );
                    for page in 6..9 {
                        view.text_answered(
                            page,
                            ExtractedText::Text(page_text("page".into(), 1)),
                            cx,
                        );
                    }
                    assert!(view
                        .drawn_pages()
                        .all(|(page, _, _)| view.text.pages.contains(page)));
                });
            });
        },
    );
}

#[test]
fn r2_pdf_select_all_bounds_geometry_and_releases_on_escape_blur_or_hide() {
    use crate::g2::doc_preview::selection;
    const COUNT: usize = geometry::PAGES + 4;
    run(
        |_, cx| mounted_pdf(COUNT, cx),
        |view, cx| {
            for reset in 0..3 {
                view.update(cx, |view, _| show_stack_page(view, 0));
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx);
                });
                let at = view.read_with(cx, |view, _| view.test_stack_point());
                cx.simulate_click(at, gpui::Modifiers::none());
                cx.update(|_, cx| {
                    cx.write_clipboard(
                        gpui::ClipboardKind::Standard,
                        gpui::ClipboardItem::new_string("pending PDF".into()),
                    )
                });
                cx.simulate_keystrokes("ctrl-a ctrl-c");
                for page in 0..COUNT {
                    view.update(cx, |view, cx| {
                        assert!(
                            view.text.requested.contains(&page),
                            "missing sequential request {page}"
                        );
                        show_stack_page(view, page);
                        let boxes = if page == COUNT - 2 {
                            geometry::BYTES / size_of::<Rectangle>()
                        } else {
                            1
                        };
                        view.text_answered(
                            page,
                            ExtractedText::Text(page_text(format!("page {page}"), boxes)),
                            cx,
                        );
                        assert!(view.text.pages.len() <= geometry::PAGES);
                        assert!(view.text.pages.bytes() <= geometry::BYTES);
                        assert!(view.text.pages.contains(page), "drawn page {page}");
                        if page == geometry::PAGES {
                            assert_eq!(view.text.pages.len(), geometry::PAGES);
                            assert!(
                                !view.text.pages.contains(0),
                                "page budget evicts old geometry"
                            );
                        }
                        if page == COUNT - 2 {
                            assert_eq!(view.text.pages.len(), 1);
                            assert_eq!(view.text.pages.bytes(), geometry::BYTES);
                        }
                    });
                }
                let expected = (0..COUNT)
                    .map(|page| format!("page {page}\n"))
                    .collect::<String>();
                assert_eq!(clipboard(cx).as_deref(), Some(expected.as_str()));
                match reset {
                    0 => cx.simulate_keystrokes("escape"),
                    1 => cx.update(selection::blur),
                    _ => cx.update(|window, cx| {
                        view.update(cx, |view, cx| view.set_active(false, window, cx))
                    }),
                }
                view.read_with(cx, |view, _| {
                    assert!(view.text.pages.is_empty());
                    assert!(view.text.selection.chunks.is_empty());
                    assert!(view.text.requested.is_empty());
                    assert!(!view.text.selection.engaged() && !view.text.selection.waiting());
                    assert_eq!(view.text.copy_bytes, 0);
                });
            }
        },
    );
}

pub(super) fn dense_page_text(boxes: usize) -> PageText {
    let mut text = page_text(format!("AB{}", "x".repeat(boxes - 2)), boxes);
    text.boxes[1].x1 = 20.;
    text.boxes[1].x2 = 30.;
    for (i, bounds) in text.boxes.iter_mut().enumerate().skip(2) {
        let x = (i % 200) as f64 * 0.5;
        let y = 25. + (i / 200) as f64 * 0.375;
        *bounds = Rectangle {
            x1: x,
            x2: x + 0.5,
            y1: y,
            y2: y + 0.375,
        };
    }
    text
}

#[test]
fn r4_pdf_recovers_dense_geometry_after_scrolling() {
    const BOXES: usize = 40_000;
    run(
        |_, cx| mounted_pdf(2, cx),
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let surface = &mut view.surface;
                    surface.scroll_to(surface.layout.tops[1] - 50.);
                    for page in 0..2 {
                        render_stack_page(surface, page);
                    }
                    assert_eq!(view.drawn_pages().count(), 2);
                    view.select_all_text(window, cx);
                    for page in 0..2 {
                        assert!(view.text.requested.contains(&page));
                        view.text_answered(page, ExtractedText::Text(dense_page_text(BOXES)), cx);
                    }
                    assert!(view.text.pages.bytes() <= geometry::BYTES);
                    assert!(view.text.pages.contains(0));
                    assert!(!view.text.pages.contains(1));
                    for _ in 0..3 {
                        view.layout_text(view.text.frame, window, cx);
                        assert!(view.text.requested.is_empty());
                    }

                    view.surface.scroll_to(view.surface.layout.tops[1]);
                    assert_eq!(
                        view.drawn_pages().map(|(id, _, _)| id).collect::<Vec<_>>(),
                        [1]
                    );
                    view.layout_text(view.text.frame, window, cx);
                    assert_eq!(view.text.requested.iter().copied().collect::<Vec<_>>(), [1]);
                    view.text_answered(1, ExtractedText::Text(dense_page_text(BOXES)), cx);
                    assert_eq!(view.text.pages.bytes(), BOXES * size_of::<Rectangle>());
                    cx.notify();
                });
                window.refresh();
                window.draw(cx);
            });
            let rect = view.read_with(cx, |view, _| {
                let (_, top, height) = view.drawn_pages().next().expect("recovered page");
                Bounds::new(
                    view.text.frame.origin + point(px(0.), px(top as f32)),
                    size(px(view.surface.width as f32), px(height as f32)),
                )
            });
            let at = |x: f32| rect.origin + point(rect.size.width * x, rect.size.height * 0.15);
            drag_points(at(0.11), at(0.29), cx);
            view.read_with(cx, |view, _| {
                let band = view
                    .text
                    .highlight_bands(1, rect)
                    .expect("selected page")
                    .collect::<Vec<_>>();
                assert_eq!(
                    band,
                    [rect_on_page(
                        rect,
                        (100., 100.),
                        Rectangle {
                            x1: 10.,
                            x2: 30.,
                            y1: 10.,
                            y2: 20.,
                        }
                    )
                    .expect("two-character highlight")]
                );
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("AB"));
        },
    );
}

#[test]
fn r3_pdf_parked_press_is_dropped_when_text_exceeds_the_cap() {
    run(
        |_, cx| mounted_pdf(1, cx),
        |view, cx| {
            let at = view.read_with(cx, |view, _| view.test_page_center());
            cx.simulate_click(at, gpui::Modifiers::none());
            view.update(cx, |view, cx| {
                assert!(view.text.press.is_some());
                view.text_answered(
                    0,
                    ExtractedText::Text(page_text("x".repeat(COPY_BYTES), 0)),
                    cx,
                );
                assert!(view.text.press.is_none());
                assert!(view.text.requested.is_empty());
            });
            cx.simulate_click(at, gpui::Modifiers::none());
            view.read_with(cx, |view, _| assert!(view.text.requested.contains(&0)));
        },
    );
}

#[test]
fn r2_idle_pdf_mouse_down_out_emits_no_notification() {
    use crate::g2::doc_preview::selection::tests::mounted::{assert_idle_click_silent, run_inset};
    run_inset(
        |_, cx| mounted_pdf(1, cx),
        |view, cx| assert_idle_click_silent(&view, cx),
    );
}

#[test]
fn r5_pdf_press_prioritizes_deferred_drawn_geometry() {
    const BOXES: usize = 40_000;
    run(
        |_, cx| mounted_pdf(2, cx),
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    let surface = &mut view.surface;
                    surface.scroll_to(surface.layout.tops[1] - 50.);
                    for page in 0..2 {
                        render_stack_page(surface, page);
                    }
                    view.select_all_text(window, cx);
                    for page in 0..2 {
                        assert!(view.text.requested.contains(&page));
                        view.text_answered(page, ExtractedText::Text(dense_page_text(BOXES)), cx);
                    }
                    assert_eq!(view.text.deferred_geometry, BTreeSet::from([1]));
                    assert!(view.text.pages.contains(0));
                    cx.notify();
                });
                window.refresh();
                window.draw(cx);
            });
            let rect = view.read_with(cx, |view, _| {
                let (_, top, height) = view.drawn_pages().nth(1).expect("second drawn page");
                Bounds::new(
                    view.text.frame.origin + point(px(0.), px(top as f32)),
                    size(px(view.surface.width as f32), px(height as f32)),
                )
            });
            let at = |x| rect.origin + point(rect.size.width * x, rect.size.height * 0.15);
            drag_points(at(0.11), at(0.29), cx);
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    assert_eq!(view.text.requested, BTreeSet::from([1]));
                    view.text_answered(1, ExtractedText::Text(dense_page_text(BOXES)), cx);
                    for _ in 0..3 {
                        view.layout_text(view.text.frame, window, cx);
                        assert!(view.text.requested.is_empty());
                    }
                    assert_eq!(view.drawn_pages().count(), 2);
                    assert_eq!(view.text.deferred_geometry, BTreeSet::from([0]));
                    assert!(!view.text.pages.contains(0));
                    assert!(view.text.pages.contains(1));
                    assert!(view.text.pages.bytes() <= geometry::BYTES);
                    assert!(view.text.press.is_none());
                    assert_eq!(
                        view.text
                            .highlight_bands(1, rect)
                            .expect("selected page")
                            .collect::<Vec<_>>(),
                        [rect_on_page(
                            rect,
                            (100., 100.),
                            Rectangle {
                                x1: 10.,
                                x2: 30.,
                                y1: 10.,
                                y2: 20.,
                            }
                        )
                        .expect("two-character highlight")]
                    );
                });
            });
            cx.simulate_keystrokes("ctrl-c");
            assert_eq!(clipboard(cx).as_deref(), Some("AB"));
        },
    );
}

#[test]
fn r5_pdf_oversize_geometry_drops_parked_press() {
    run(
        |_, cx| mounted_pdf(1, cx),
        |view, cx| {
            let at = view.read_with(cx, |view, _| view.test_page_center());
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    assert!(view.text.press.is_some());
                    let boxes = geometry::BYTES / size_of::<Rectangle>() + 1;
                    view.text_answered(0, ExtractedText::Text(dense_page_text(boxes)), cx);
                    assert_eq!(view.text.oversized_geometry, BTreeSet::from([0]));
                    for _ in 0..3 {
                        assert!(view.text.press.is_none());
                        assert!(view.text.requested.is_empty());
                        view.layout_text(view.text.frame, window, cx);
                    }
                    assert!(view.text.pages.is_empty());
                });
            });
        },
    );
}
