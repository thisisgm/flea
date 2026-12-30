use super::{file, local, meta, open, pump};
use crate::{
    g2::doc_preview::{render, PdfView},
    state::Shell,
    window::selection_preview::Mounted,
};
use flea::ui_logic_status_feedback::{messages::MESSAGE_MS, status::Hint};
use gpui::{ClipboardItem, Entity, Modifiers, RenderImage, TestAppContext, VisualTestContext};
use std::{sync::Arc, time::Duration};

fn column_pdf(
    cx: &mut TestAppContext,
    pages: usize,
) -> (Entity<Shell>, VisualTestContext, Entity<PdfView>) {
    let (shell, mut cx) = open(cx, "/files");
    super::super::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("book.pdf", "application-pdf", "PDF", 0o100644),
            file("next.txt", "text-x-generic", "Text", 0o100644),
        ],
        2,
    );
    let asks = local(&shell, &mut cx, "/files");
    meta(&shell, &mut cx, &asks, "");
    let pdf = shell.read_with(&cx, |shell, cx| {
        let preview = shell.selection_preview(0).expect("column").read(cx);
        let Mounted::Pdf(pdf) = &preview.pending.as_ref().expect("pending PDF").mounted else {
            panic!("PDF mounted");
        };
        pdf.clone()
    });
    pdf.update(&mut cx, |pdf, cx| {
        let surface = &mut pdf.surface;
        surface.set_active(true, 0);
        surface.opening(1);
        surface.set_frame(440., 700., 1., 8.);
        surface.reply(
            render::Reply::Opened {
                doc: 1,
                sizes: vec![(440., 1100.); pages],
                read: pages,
            },
            0,
        );
        surface.reply(
            render::Reply::Rendered {
                doc: 1,
                page: 0,
                width: 440,
                image: Arc::new(RenderImage::from_bgra(4, 4, vec![255; 64]).expect("page image")),
                took: Duration::ZERO,
            },
            0,
        );
        assert_eq!(surface.shown_page(), Some(0));
        cx.notify();
    });
    pump(&mut cx);
    (shell, cx, pdf)
}

fn footer(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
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
}

fn exercise_pdf_limit(cx: &mut TestAppContext, pages: usize, bytes: usize, notice: &str) {
    render::without_threads(|| {
        let (shell, mut cx, pdf) = column_pdf(cx, pages);
        let block_copy = |cx: &mut VisualTestContext| {
            let at = pdf.read_with(cx, |pdf, _| pdf.test_stack_point());
            cx.simulate_click(at, Modifiers::none());
            cx.update(|window, cx| window.focus(&shell.read(cx).focus.clone(), cx));
            pdf.read_with(cx, |pdf, _| assert!(pdf.test_text_engaged()));
            assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));
            cx.update(|_, cx| {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string("PDF sentinel".into()),
                )
            });
            pump(cx);
            cx.simulate_keystrokes("ctrl-a ctrl-c");
            pdf.read_with(cx, |pdf, _| assert!(pdf.test_copy_waiting()));
            pdf.update(cx, |pdf, cx| {
                for page in 0..pages {
                    pdf.test_reply_copy_page(page, bytes, cx);
                }
                assert!(pdf.test_copy_limited());
                assert!(!pdf.test_copy_waiting());
            });
            assert!(pump(cx).iter().all(|line| !line.contains(r#""c":"paths""#)));
            assert_eq!(footer(&shell, cx), notice);
        };

        block_copy(&mut cx);
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(MESSAGE_MS + 1));
        pump(&mut cx);
        assert!(footer(&shell, &mut cx).is_empty());

        cx.simulate_keystrokes("ctrl-c");
        assert!(pump(&mut cx)
            .iter()
            .all(|line| !line.contains(r#""c":"paths""#)));
        assert_eq!(footer(&shell, &mut cx), notice);
        assert_eq!(
            cx.update(|_, cx| cx
                .read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text()))
                .as_deref(),
            Some("PDF sentinel")
        );
        shell.update(&mut cx, |shell, cx| {
            let line = shell.footer(cx).read(cx).message_line();
            line.update(cx, |line, cx| {
                line.update(cx, |messages, now| {
                    messages.say("Covering footer error", true, "", Hint::None, now);
                });
            });
        });
        assert_eq!(footer(&shell, &mut cx), "Covering footer error");
        cx.simulate_keystrokes("escape");
        pump(&mut cx);
        assert_eq!(footer(&shell, &mut cx), "Covering footer error");
        pdf.read_with(&cx, |pdf, _| assert!(!pdf.test_copy_limited()));
        cx.simulate_keystrokes("escape");
        pump(&mut cx);
        assert!(footer(&shell, &mut cx).is_empty());
        cx.simulate_keystrokes("ctrl-c");
        assert!(pump(&mut cx)
            .iter()
            .any(|line| line.contains(r#""c":"paths""#)));
        pdf.read_with(&cx, |pdf, _| assert!(!pdf.test_copy_limited()));

        block_copy(&mut cx);
        shell.update(&mut cx, |shell, cx| {
            shell.status_note("Newer footer note", cx)
        });
        cx.update(crate::g2::doc_preview::selection::clear_window);
        assert_eq!(footer(&shell, &mut cx), "Newer footer note");
        pdf.read_with(&cx, |pdf, _| assert!(!pdf.test_copy_limited()));
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    });
}

#[gpui::test]
fn r4_pdf_page_cap_renews_and_releases_its_footer_note(cx: &mut TestAppContext) {
    exercise_pdf_limit(
        cx,
        4097,
        0,
        "PDF selection exceeds the 4096-page copy limit.",
    );
}

#[gpui::test]
fn r4_pdf_byte_cap_renews_and_releases_its_footer_note(cx: &mut TestAppContext) {
    exercise_pdf_limit(
        cx,
        9,
        1024 * 1024 - 1,
        "PDF selection exceeds the 8 MiB copy limit.",
    );
}

#[gpui::test]
fn r3_csv_limits_report_in_the_shell_footer(cx: &mut TestAppContext) {
    use super::super::preview_tests as look;
    use crate::g2::quick_look_overlay::{doc::View, Body};

    let (shell, mut cx, mut requests) = look::opened(cx);
    super::super::test_shell::land(
        &shell,
        &mut cx,
        "/files",
        vec![
            look::file("oversize.csv", "text-csv"),
            look::file("partial.csv", "text-csv"),
        ],
        2,
    );
    super::super::test_shell::set_cursor(&shell, &mut cx, 0);
    look::press(&mut cx, "space");
    let asks = look::sent(&mut requests, "code");
    look::answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"code","token":{},"slot":"look","state":"large"}}"#,
            look::token(&asks[0])
        ),
    );
    assert_eq!(
        footer(&shell, &mut cx),
        "CSV preview exceeds the 1 MiB limit."
    );
    look::press(&mut cx, "space");

    super::super::test_shell::set_cursor(&shell, &mut cx, 1);
    let _ = look::sent(&mut requests, "code");
    look::press(&mut cx, "space");
    let asks = look::sent(&mut requests, "code");
    look::answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"code","token":{},"slot":"look","state":"plain","first":1,"total":2,"records":2,"firstRecord":1,"lines":[[0,"Name,Other"],[0,"alpha,1"]]}}"#,
            look::token(&asks[0])
        ),
    );
    let Some(Body::Doc(doc)) = look::body(&shell, &mut cx) else {
        panic!("CSV card");
    };
    let View::Table(table) = &doc.view else {
        panic!("CSV table");
    };
    table.update(&mut cx, |table, _| table.feed.records = 4);
    look::press(&mut cx, "ctrl-a ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()))
            .as_deref(),
        Some("Name\tOther\nalpha\t1\n")
    );
    assert_eq!(
        footer(&shell, &mut cx),
        "Copied available rows only. Full copy limit: 1 MiB."
    );
    cx.update(|_, cx| doc.close(cx));
    assert!(footer(&shell, &mut cx).is_empty());
    look::close(&shell, &mut cx);
}
