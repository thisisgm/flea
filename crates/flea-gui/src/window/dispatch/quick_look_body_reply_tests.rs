//! The card accepts only its pending font sample or PDF copy, leaving another surface's replies untouched.
use super::preview_tests::{body, close, draw, file, opened, sent};
use super::test_shell::{land, set_cursor};
use crate::{
    backend::Event,
    g2::quick_look_overlay::{doc::View, Body},
    state::Shell,
};
use flea::ui_logic_doc_preview::{font::next_look_id, pdf::Fetch};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "quick_look_hold_tests.rs"]
mod hold;

#[gpui::test]
fn a_drained_backend_fails_the_mounted_code_read(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("notes.txt", "text-plain")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert_eq!(sent(&mut requests, "code").len(), 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.receive(0, Event::Drained, window, cx))
    });
    draw(&mut cx);
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "previewOpen", &[]),
        "true"
    );
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "previewState", &[]),
        "This file could not be read."
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_drained_backend_preserves_an_already_loaded_code_document(cx: &mut TestAppContext) {
    use super::preview_tests::{answer, code_reply, token};
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("notes.txt", "text-plain")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let asks = sent(&mut requests, "code");
    answer(
        &shell,
        &mut cx,
        code_reply(token(&asks[0]), &["complete"], 1),
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.receive(0, Event::Drained, window, cx))
    });
    draw(&mut cx);
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "previewState", &[]),
        "ready"
    );
    // EY-447: previewText reads the card's own lines, as IpcPreviewState's look.textShown does.
    assert_eq!(
        crate::window::u07_tests::read(&shell, &mut cx, "previewText", &[]),
        "complete"
    );
    close(&shell, &mut cx);
}

fn route(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: String) -> bool {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.quick_look_line(0, &Event::Producer(line), window, cx)
        })
    })
}

#[gpui::test]
fn font_mount_sends_its_first_ask_before_layout(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("Inter.ttf", "font-x-generic")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    std::iter::from_fn(&mut requests).for_each(drop);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.open_quick_look(0, window, cx));
        })
    });
    let asks = sent(&mut requests, "fontlook");
    assert_eq!(asks.len(), 1, "mount asks without waiting for layout");
    assert_eq!(
        asks[0].get("path").and_then(flea::jsondoc::Json::as_str),
        Some("/files/Inter.ttf")
    );
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("font mounted")
    };
    let View::Font(font) = doc.view else {
        panic!("font view")
    };
    assert_eq!(
        asks[0].get("id").and_then(flea::jsondoc::Json::as_f64),
        Some(cx.read(|cx| font.read(cx).page.pending) as f64)
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn an_unrevealed_card_does_not_accept_an_invisible_close_click(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("Inter.ttf", "font-x-generic")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let reveal_refusal = |cx: &mut VisualTestContext| {
        let preview = shell.read_with(cx, |shell, _| {
            shell.quick_look.as_ref().unwrap().view.clone()
        });
        preview.update(cx, |view, cx| {
            view.subject.as_mut().unwrap().body = Body::CannotShow {
                sentence: "Cannot preview".into(),
                error: true,
                controls: Vec::new(),
            };
            view.reveal(cx);
        });
    };
    reveal_refusal(&mut cx);
    draw(&mut cx);
    let at = cx
        .debug_bounds("pv1-close")
        .expect("visible close slot")
        .center();
    cx.simulate_keystrokes("escape space");
    draw(&mut cx);
    assert!(!shell.read_with(&cx, |shell, cx| shell
        .quick_look
        .as_ref()
        .unwrap()
        .view
        .read(cx)
        .is_revealed()));
    assert!(cx.debug_bounds("pv1-close").is_none());
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, cx| shell
        .quick_look
        .as_ref()
        .unwrap()
        .view
        .read(cx)
        .is_open()));
    reveal_refusal(&mut cx);
    draw(&mut cx);
    let at = cx
        .debug_bounds("pv1-close")
        .expect("revealed control")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(&mut cx);
    assert!(
        !shell.read_with(&cx, |shell, cx| shell
            .quick_look
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .is_open()),
        "a subsequent visible click closes normally"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn another_font_surface_keeps_its_own_reply(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("Inter.ttf", "font-x-generic")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("font mounted")
    };
    let View::Font(font) = doc.view else {
        panic!("font view")
    };
    let pending = cx.read(|cx| font.read(cx).page.pending);
    assert_ne!(pending, 0);
    let other = next_look_id();
    assert!(
        !route(
            &shell,
            &mut cx,
            format!(r#"{{"t":"fontlooked","id":{other},"err":"column reply"}}"#)
        ),
        "the column's reply must reach its router"
    );
    assert!(!cx.read(|cx| font.read(cx).page.failed()));
    assert!(route(
        &shell,
        &mut cx,
        format!(r#"{{"t":"fontlooked","id":{pending},"err":"card reply"}}"#)
    ));
    assert!(cx.read(|cx| font.read(cx).page.failed()));
    close(&shell, &mut cx);
}

#[gpui::test]
fn another_pdf_surface_keeps_its_own_copy_reply(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let (shell, mut cx, _requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("book.pdf", "application-pdf")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("PDF mounted")
    };
    let View::Pdf(pdf) = doc.view else {
        panic!("PDF view")
    };
    pdf.update(&mut cx, |pdf, _| pdf.surface.fetch = Fetch::Waiting(71));
    assert!(!route(
        &shell,
        &mut cx,
        r#"{"t":"pdfcopied","id":72,"err":"column reply"}"#.into()
    ));
    assert_eq!(
        cx.read(|cx| pdf.read(cx).surface.fetch.clone()),
        Fetch::Waiting(71)
    );
    assert!(route(
        &shell,
        &mut cx,
        r#"{"t":"pdfcopied","id":71,"err":"card reply"}"#.into()
    ));
    assert_eq!(
        cx.read(|cx| pdf.read(cx).surface.fetch.clone()),
        Fetch::Failed { stalled: false }
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_video_strip_opens_rearms_and_hides_after_contact(cx: &mut TestAppContext) {
    use super::quick_look_body_tests::{mounted, open_kind};
    use crate::window::u07_tests::read;
    use flea::ui_logic_media_preview::frame::Event;
    use std::time::Duration;

    let (shell, mut cx, _requests, script) = mounted(cx);
    open_kind(&shell, &mut cx, "clip.mp4");
    for event in [
        Event::Loaded {
            video: true,
            duration_ms: 20_000,
        },
        Event::Playing,
    ] {
        assert!(script.feeds.borrow()[0].event(event));
    }
    script.frame();
    draw(&mut cx);
    let visible = |cx: &mut VisualTestContext| {
        read(&shell, cx, "previewStrip", &[]).starts_with(r#"{"visible":true,"#)
    };
    assert!(visible(&mut cx), "a playing video's strip starts visible");
    cx.advance_clock(Duration::from_secs(3));
    draw(&mut cx);
    let point = read(&shell, &mut cx, "previewSliderCentre", &[])
        .split_whitespace()
        .map(|value| value.parse::<f32>().unwrap())
        .collect::<Vec<_>>();
    cx.simulate_mouse_move(
        gpui::point(gpui::px(point[0]), gpui::px(point[1])),
        None,
        gpui::Modifiers::none(),
    );
    draw(&mut cx);
    cx.advance_clock(Duration::from_secs(3));
    draw(&mut cx);
    assert!(
        visible(&mut cx),
        "contact restarts the four-second interval"
    );
    cx.advance_clock(Duration::from_secs(2));
    draw(&mut cx);
    assert!(!visible(&mut cx), "an idle playing video hides its strip");
    assert!(script.feeds.borrow()[0].event(Event::Paused));
    draw(&mut cx);
    assert!(
        visible(&mut cx),
        "a paused video keeps its controls visible"
    );
    cx.advance_clock(Duration::from_secs(5));
    draw(&mut cx);
    assert!(visible(&mut cx));
    close(&shell, &mut cx);
}

#[path = "quick_look_body_reply_tests_pdf_controls.rs"]
mod pdf_controls;
