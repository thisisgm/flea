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
