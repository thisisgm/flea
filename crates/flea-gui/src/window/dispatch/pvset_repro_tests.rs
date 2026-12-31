//! PVSET candidates exercised through the mounted window and its actual keyboard sheet.
use super::previewtypes_tests::pump;
use crate::window::u07_tests::read;
use gpui::TestAppContext;

#[gpui::test]
fn pvset_repro_pdf_pages_the_viewport_without_skipping_a_tall_page(cx: &mut TestAppContext) {
    crate::g2::doc_preview::render::without_threads(|| {
        let (shell, mut cx, pdf) = super::pb_preview_fixture::pdf(cx);
        pdf.update(&mut cx, |pdf, cx| {
            pdf.surface.sizes = vec![(612., 4000.); 3];
            pdf.surface.set_frame(pdf.frame.0, pdf.frame.1, 1., 9.);
            cx.notify();
        });
        pump(&mut cx);
        for focused in [false, true] {
            if focused {
                cx.simulate_keystrokes("ctrl-tab");
            }
            pump(&mut cx);
            for (forward, back) in [("shift-f->F", "shift-b->B"), ("ctrl-d", "ctrl-u")] {
                if !focused && forward == "ctrl-d" {
                    continue;
                }
                let height = pdf.read_with(&cx, |pdf, _| pdf.surface.view_height);
                assert!(height > 0.);
                cx.simulate_keystrokes(forward);
                pump(&mut cx);
                pdf.read_with(&cx, |pdf, _| {
                    assert_eq!(pdf.surface.page, 0, "{forward} keeps the tall first page");
                    assert_eq!(pdf.surface.view_top, height, "one viewport of content");
                });
                assert_eq!(read(&shell, &mut cx, "columnPdfPage", &[]), "0");
                cx.simulate_keystrokes(back);
                pump(&mut cx);
                assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.surface.view_top), 0.);
                cx.simulate_keystrokes(back);
                pump(&mut cx);
                assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.surface.view_top), 0.);
            }
        }
        let height = pdf.read_with(&cx, |pdf, _| pdf.surface.view_height);
        cx.simulate_keystrokes("pagedown");
        pump(&mut cx);
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.surface.view_top), height);
        cx.simulate_keystrokes("pageup");
        pump(&mut cx);
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.surface.view_top), 0.);
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    });
}

#[gpui::test]
fn pvset_repro_size_sheet_announces_through_the_painted_footer(cx: &mut TestAppContext) {
    let (shell, mut cx) = super::test_shell::open_root(cx, "default");
    super::test_shell::land(&shell, &mut cx, "/files", Vec::new(), 1);
    for (query, expected) in [
        (
            "l a r g e r",
            "Text size 16 px. Ctrl+Shift+0 follows system again",
        ),
        ("r e s e t", "Text size follows system, 14 px"),
        (
            "s m a l l e r",
            "Text size 12 px. Ctrl+Shift+0 follows system again",
        ),
    ] {
        shell.update_in(&mut cx, |shell, window, cx| shell.open_sheet(window, cx));
        pump(&mut cx);
        cx.simulate_keystrokes(query);
        cx.simulate_keystrokes("enter");
        pump(&mut cx);
        assert_eq!(read(&shell, &mut cx, "keymapSheetOpen", &[]), "false");
        assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), expected);
        shell.read_with(&cx, |shell, cx| {
            let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
            let message = footer.message_line();
            let line = message.read(cx);
            assert_eq!(line.drawn().primary.as_ref(), expected);
            assert_eq!(line.painted.get("primary").unwrap().text.as_ref(), expected);
        });
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
