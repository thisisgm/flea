use super::*;

#[test]
fn triple_click_selects_pdf_line_with_cached_or_deferred_geometry() {
    use crate::g2::doc_preview::selection::tests::mounted::click_count;
    for cached in [true, false] {
        run(
            |_, cx| mounted_pdf(1, cx),
            |view, cx| {
                let at = view.read_with(cx, |view, _| {
                    let (x, y, w, h) = view.single_rect().expect("drawn PDF");
                    view.text.frame.origin
                        + point(px((x + 0.15 * w) as f32), px((y + 0.55 * h) as f32))
                });
                let reply = |view: &mut PdfView, cx: &mut Context<PdfView>| {
                    let mut text = page_text("First line\nSecond line".into(), 22);
                    for rect in &mut text.boxes[11..] {
                        rect.y1 = 50.;
                        rect.y2 = 60.;
                    }
                    view.apply(
                        Reply::Text {
                            doc: 1,
                            page: 0,
                            text: ExtractedText::Text(text),
                        },
                        cx,
                    );
                };
                if cached {
                    view.update(cx, |view, cx| {
                        view.request_text(0);
                        reply(view, cx);
                        assert!(view.text.pages.contains(0));
                    });
                }
                click_count(at, 3, cx);
                if !cached {
                    view.update(cx, |view, cx| {
                        let press = view.text.press.as_ref().expect("deferred triple-click");
                        assert_eq!(press.event.click_count, 3);
                        assert!(press.released);
                        reply(view, cx);
                    });
                    cx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                }
                cx.simulate_keystrokes("ctrl-c");
                assert_eq!(clipboard(cx).as_deref(), Some("Second line"));
            },
        );
    }
}
