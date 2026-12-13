use super::*;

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
                        view.text_answered(page, Some(page_text("page".into(), 1)), cx);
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
                        view.text_answered(page, Some(page_text("page".into(), 1)), cx);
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
                    window.draw(cx).clear(cx);
                });
                let at = view.read_with(cx, |view, _| view.test_stack_point());
                cx.simulate_click(at, gpui::Modifiers::none());
                cx.update(|_, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string("pending PDF".into()))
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
                            Some(page_text(format!("page {page}"), boxes)),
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
