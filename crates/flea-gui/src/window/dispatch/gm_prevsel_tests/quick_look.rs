use super::super::{
    preview_tests::{answer, body, close, code_reply, draw, file, opened, press, sent, token},
    test_shell::{land, set_cursor},
};
use crate::g2::quick_look_overlay::{doc::View, Body};
use gpui::{ClipboardItem, Modifiers, TestAppContext, VisualTestContext};

fn copy(cx: &mut VisualTestContext, label: &str) -> Option<String> {
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(label.to_owned()),
        )
    });
    press(cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()))
            .as_deref(),
        Some(label)
    );
    press(cx, "ctrl-a ctrl-c");
    cx.update(|_, cx| {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
    })
}

#[gpui::test]
fn r2_quick_look_select_all_copies_the_complete_code_document(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("example.rs", "text-x-rust")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let asks = sent(&mut requests, "code");
    let source = ["fn main() {", "    println!(42);", "}"];
    answer(
        &shell,
        &mut cx,
        code_reply(token(&asks[0]), &source, source.len()),
    );
    assert_eq!(
        copy(&mut cx, "before code").as_deref(),
        Some(source.join("\n").as_str())
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn r2_quick_look_html_select_all_copies_source_only(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("example.html", "text-html")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("HTML card");
    };
    let View::Html(html) = doc.view else {
        panic!("HTML view");
    };
    assert_eq!(
        copy(&mut cx, "rendered before").as_deref(),
        Some("rendered before")
    );
    press(&mut cx, "r");
    html.read_with(&cx, |html, _| assert!(html.doc.source_view()));
    let asks = sent(&mut requests, "code");
    let source = ["<main>", "  <p>Complete page</p>", "</main>"];
    answer(
        &shell,
        &mut cx,
        code_reply(token(&asks[0]), &source, source.len()),
    );
    assert_eq!(
        copy(&mut cx, "before source").as_deref(),
        Some(source.join("\n").as_str())
    );
    press(&mut cx, "r");
    html.read_with(&cx, |html, _| assert!(!html.doc.source_view()));
    assert_eq!(
        copy(&mut cx, "rendered after").as_deref(),
        Some("rendered after")
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn r2_pdf_without_layout_claims_shell_ctrl_a_while_listing_is_focused(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::render::{self, Reply};

    use std::{sync::Arc, time::Duration};

    let (shell, mut cx, _) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("book.pdf", "application-pdf"),
            file("other.rs", "text-x-rust"),
        ],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    render::without_threads(|| press(&mut cx, "space"));
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("PDF card");
    };
    let View::Pdf(pdf) = doc.view else {
        panic!("PDF view");
    };
    pdf.update(&mut cx, |pdf, cx| {
        pdf.surface.opening(77);
        pdf.apply(
            Reply::Opened {
                doc: 77,
                sizes: vec![(100., 100.)],
                read: 1,
            },
            cx,
        );
        let image = Arc::new(crate::image_frame::still(image::RgbaImage::new(4, 4)));
        pdf.apply(
            Reply::Rendered {
                doc: 77,
                page: 0,
                width: 400,
                image,
                took: Duration::ZERO,
            },
            cx,
        );
    });
    draw(&mut cx);
    let at = pdf.read_with(&cx, |pdf, _| pdf.test_page_center());
    cx.update(|window, cx| {
        let focus = shell.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_click(at, Modifiers::none());
    pdf.update(&mut cx, |pdf, cx| {
        pdf.test_reply_without_boxes(77, "Text without geometry", cx)
    });
    draw(&mut cx);
    pdf.read_with(&cx, |pdf, _| assert!(pdf.test_text_engaged()));
    assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));
    let selected = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.len()
    });
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("before PDF copy".into()),
        )
    });
    press(&mut cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()))
            .as_deref(),
        Some("before PDF copy")
    );
    press(&mut cx, "ctrl-a");
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .selected
            .len()),
        selected
    );
    press(&mut cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()))
            .as_deref(),
        Some("Text without geometry\n")
    );
    close(&shell, &mut cx);
}
