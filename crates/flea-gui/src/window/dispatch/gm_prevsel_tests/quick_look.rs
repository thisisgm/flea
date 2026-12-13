use super::super::{
    preview_tests::{answer, body, close, code_reply, draw, file, opened, press, sent, token},
    test_shell::{land, set_cursor},
};
use crate::g2::quick_look_overlay::{doc::View, Body};
use gpui::{ClipboardItem, Modifiers, TestAppContext, VisualTestContext};

fn copy(cx: &mut VisualTestContext, label: &str) -> Option<String> {
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(label.to_owned())));
    press(cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some(label)
    );
    press(cx, "ctrl-a ctrl-c");
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[gpui::test]
fn r2_quick_look_select_all_copies_the_complete_code_document(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    land(
        &shell,
        cx,
        "/files",
        vec![file("example.rs", "text-x-rust")],
        1,
    );
    set_cursor(&shell, cx, 0);
    press(cx, "space");
    let asks = sent(&mut requests, "code");
    let source = ["fn main() {", "    println!(42);", "}"];
    answer(
        &shell,
        cx,
        code_reply(token(&asks[0]), &source, source.len()),
    );
    assert_eq!(
        copy(cx, "before code").as_deref(),
        Some(source.join("\n").as_str())
    );
    close(&shell, cx);
}

#[gpui::test]
fn r2_quick_look_html_select_all_copies_source_only(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    land(
        &shell,
        cx,
        "/files",
        vec![file("example.html", "text-html")],
        1,
    );
    set_cursor(&shell, cx, 0);
    press(cx, "space");
    let Some(Body::Doc(doc)) = body(&shell, cx) else {
        panic!("HTML card");
    };
    let View::Html(html) = doc.view else {
        panic!("HTML view");
    };
    assert_eq!(
        copy(cx, "rendered before").as_deref(),
        Some("rendered before")
    );
    press(cx, "r");
    html.read_with(cx, |html, _| assert!(html.doc.source_view()));
    let asks = sent(&mut requests, "code");
    let source = ["<main>", "  <p>Complete page</p>", "</main>"];
    answer(
        &shell,
        cx,
        code_reply(token(&asks[0]), &source, source.len()),
    );
    assert_eq!(
        copy(cx, "before source").as_deref(),
        Some(source.join("\n").as_str())
    );
    press(cx, "r");
    html.read_with(cx, |html, _| assert!(!html.doc.source_view()));
    assert_eq!(
        copy(cx, "rendered after").as_deref(),
        Some("rendered after")
    );
    close(&shell, cx);
}

#[gpui::test]
fn r2_pdf_without_layout_claims_shell_ctrl_a_while_listing_is_focused(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::render::{self, Reply};
    use gpui::RenderImage;
    use std::{sync::Arc, time::Duration};

    let (shell, cx, _) = opened(cx);
    land(
        &shell,
        cx,
        "/files",
        vec![
            file("book.pdf", "application-pdf"),
            file("other.rs", "text-x-rust"),
        ],
        1,
    );
    set_cursor(&shell, cx, 0);
    render::without_threads(|| press(cx, "space"));
    let Some(Body::Doc(doc)) = body(&shell, cx) else {
        panic!("PDF card");
    };
    let View::Pdf(pdf) = doc.view else {
        panic!("PDF view");
    };
    pdf.update(cx, |pdf, cx| {
        pdf.surface.opening(77);
        pdf.apply(
            Reply::Opened {
                doc: 77,
                sizes: vec![(100., 100.)],
                read: 1,
            },
            cx,
        );
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(4, 4),
        )]));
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
    draw(cx);
    let at = pdf.read_with(cx, |pdf, _| pdf.test_page_center());
    cx.update(|window, cx| {
        let focus = shell.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    cx.simulate_click(at, Modifiers::none());
    pdf.update(cx, |pdf, cx| {
        pdf.test_reply_without_boxes(77, "Text without geometry", cx)
    });
    draw(cx);
    pdf.read_with(cx, |pdf, _| assert!(pdf.test_text_engaged()));
    assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));
    let selected = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().selected.len()
    });
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before PDF copy".into())));
    press(cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("before PDF copy")
    );
    press(cx, "ctrl-a");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .selected
            .len()),
        selected
    );
    press(cx, "ctrl-c");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some("Text without geometry\n")
    );
    close(&shell, cx);
}
