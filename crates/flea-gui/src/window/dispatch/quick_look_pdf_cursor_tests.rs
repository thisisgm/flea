//! End-to-end Shell tests for Quick Look stepping across mixed folders containing PDFs.
use crate::window::dispatch::{
    preview_tests::{body, close, draw, file, opened},
    test_shell::{land, set_cursor},
};
use crate::{
    g2::{
        doc_preview::{render, PdfView},
        quick_look_overlay::{doc::View, Body},
    },
    state::Shell,
    window::u07_tests::read,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

fn subject_name(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .subject()
            .unwrap()
            .name
            .clone()
    })
}

fn mounted_pdf(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<PdfView> {
    let Some(Body::Doc(doc)) = body(shell, cx) else {
        panic!("expected mounted document in Quick Look");
    };
    let View::Pdf(pdf) = doc.view else {
        panic!("expected mounted PDF view in Quick Look");
    };
    pdf
}

fn step_after_burst(cx: &mut VisualTestContext, key: &str) {
    cx.advance_clock(Duration::from_millis(120));
    cx.simulate_keystrokes(key);
    draw(cx);
}

#[gpui::test]
fn mixed_folder_steps_across_text_and_fitted_pdf_while_quick_look_stays_open(
    cx: &mut TestAppContext,
) {
    render::without_threads(|| {
        let (shell, mut cx, _requests) = opened(cx);
        land(
            &shell,
            &mut cx,
            "/files",
            vec![
                file("a.txt", "text-plain"),
                file("b.pdf", "application-pdf"),
                file("c.txt", "text-plain"),
            ],
            3,
        );
        set_cursor(&shell, &mut cx, 0);
        cx.simulate_keystrokes("space");
        draw(&mut cx);
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(subject_name(&shell, &mut cx), "a.txt");

        step_after_burst(&mut cx, "down");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
        assert_eq!(read(&shell, &mut cx, "previewKind", &[]), "pdf");
        assert_eq!(subject_name(&shell, &mut cx), "b.pdf");

        let pdf = mounted_pdf(&shell, &mut cx);
        pdf.update(&mut cx, |pdf, cx| {
            pdf.surface.sizes = vec![(440., 1100.); 3];
            cx.notify();
        });
        draw(&mut cx);

        // Page-turn keys keep turning pages on the fitted PDF without moving the listing cursor.
        for (key, page) in [
            ("right", "1"),
            ("pagedown", "2"),
            ("left", "1"),
            ("pageup", "0"),
            ("shift-f->F", "1"),
            ("shift-b->B", "0"),
        ] {
            cx.simulate_keystrokes(key);
            draw(&mut cx);
            assert_eq!(
                read(&shell, &mut cx, "cursor", &[]),
                "1",
                "{key} keeps cursor"
            );
            assert_eq!(
                read(&shell, &mut cx, "previewPdfPage", &[]),
                page,
                "{key} turns to page {page}"
            );
        }

        // Down steps past the fitted PDF to c.txt, and Up walks back through b.pdf to a.txt.
        step_after_burst(&mut cx, "down");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "2");
        assert_eq!(subject_name(&shell, &mut cx), "c.txt");

        step_after_burst(&mut cx, "up");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
        assert_eq!(read(&shell, &mut cx, "previewKind", &[]), "pdf");
        assert_eq!(subject_name(&shell, &mut cx), "b.pdf");

        step_after_burst(&mut cx, "up");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "0");
        assert_eq!(subject_name(&shell, &mut cx), "a.txt");

        close(&shell, &mut cx);
    });
}

#[gpui::test]
fn zoomed_pdf_scrolls_and_zoom_out_resumes_mixed_folder_stepping(cx: &mut TestAppContext) {
    render::without_threads(|| {
        let (shell, mut cx, _requests) = opened(cx);
        land(
            &shell,
            &mut cx,
            "/files",
            vec![
                file("a.txt", "text-plain"),
                file("b.pdf", "application-pdf"),
                file("c.txt", "text-plain"),
            ],
            3,
        );
        set_cursor(&shell, &mut cx, 1);
        cx.simulate_keystrokes("space");
        draw(&mut cx);
        let pdf = mounted_pdf(&shell, &mut cx);
        pdf.update(&mut cx, |pdf, cx| {
            pdf.surface.sizes = vec![(440., 1100.); 3];
            cx.notify();
        });
        draw(&mut cx);
        assert!(pdf.read_with(&cx, |pdf, _| pdf.frame.1 > 0.));

        cx.simulate_keystrokes("shift-=->+");
        draw(&mut cx);
        assert_eq!(read(&shell, &mut cx, "previewPdfZoom", &[]), "1.25");

        step_after_burst(&mut cx, "down");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert!(
            pdf.read_with(&cx, |pdf, _| pdf.pan.1 > 0.),
            "zoomed PDF scrolls on Down"
        );

        step_after_burst(&mut cx, "up");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
        assert_eq!(pdf.read_with(&cx, |pdf, _| pdf.pan.1), 0.);

        cx.simulate_keystrokes("-");
        draw(&mut cx);
        assert_eq!(read(&shell, &mut cx, "previewPdfZoom", &[]), "1");

        step_after_burst(&mut cx, "down");
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), "2");
        assert_eq!(subject_name(&shell, &mut cx), "c.txt");

        close(&shell, &mut cx);
    });
}
