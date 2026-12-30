//! A refused code read draws the calm can't-show card (ql-unsupported): the binary sentence or the too-large caption, with Open With under it.
use super::{
    preview_tests::{answer, close, code_reply, draw, file, opened, press, sent, token, Lines},
    test_shell::{land, row, set_cursor},
};
use crate::{
    g2::quick_look_overlay::{Body, Hit},
    state::Shell,
    window::u07_tests::read,
};
use flea::{jsondoc::Json, protocol::RowFacts};
use gpui::{Entity, TestAppContext, VisualTestContext};

// A text icon with no known extension: the card mounts the code view and learns from the backend that the read is binary or large.
const NAME: &str = "unsupported.flea-unknown";

fn rows() -> Vec<RowFacts> {
    vec![row("alpha", true), file(NAME, "text-plain")]
}

fn refused(token: u64, state: &str) -> String {
    format!(
        r#"{{"t":"code","token":{token},"slot":"look","state":"{state}","first":1,"total":0,"lines":[]}}"#
    )
}

// Opens the card on the unknown file and answers its read with `state`.
fn refused_card(cx: &mut TestAppContext, state: &str) -> (Entity<Shell>, VisualTestContext, Lines) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(&shell, &mut cx, "/files", rows(), 1);
    set_cursor(&shell, &mut cx, 1);
    press(&mut cx, "space");
    let asked = sent(&mut requests, "code");
    answer(&shell, &mut cx, refused(token(&asked[0]), state));
    (shell, cx, requests)
}

// The body the card draws in the refusal's place; None when the mounted view draws itself.
fn calm(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Body> {
    shell.read_with(cx, |shell, cx| {
        let host = shell.quick_look.as_ref()?;
        host.view.read(cx).calm_body(cx)
    })
}

#[gpui::test]
fn a_binary_read_draws_the_calm_card_with_its_sentence(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests) = refused_card(cx, "binary");
    assert_eq!(
        calm(&shell, &mut cx),
        Some(Body::CannotShow {
            sentence: "This file cannot be previewed.".into(),
            error: false,
            controls: Vec::new(),
        }),
        "a binary read draws ql-unsupported's sentence in the calm ink, with no bar"
    );
    assert_eq!(
        read(&shell, &mut cx, "previewState", &[]),
        "This file cannot be previewed.",
        "the status keeps its sentence"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_large_read_draws_v012s_too_large_caption_in_the_calm_card(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests) = refused_card(cx, "large");
    assert_eq!(
        calm(&shell, &mut cx),
        Some(Body::CannotShow {
            sentence: "too large to preview".into(),
            error: false,
            controls: Vec::new(),
        }),
        "a large read keeps the v0.3.12 Quick Look caption (CodeRefusal.qml)"
    );
    assert_eq!(
        read(&shell, &mut cx, "previewState", &[]),
        "This file is too large to preview.",
        "the status keeps its sentence"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_plain_read_keeps_the_text_card(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(&shell, &mut cx, "/files", rows(), 1);
    set_cursor(&shell, &mut cx, 1);
    press(&mut cx, "space");
    let asked = sent(&mut requests, "code");
    answer(&shell, &mut cx, code_reply(token(&asked[0]), &["hello"], 1));
    draw(&mut cx);
    assert_eq!(
        calm(&shell, &mut cx),
        None,
        "a readable file is never the calm card"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn open_with_on_the_calm_card_opens_the_chooser_for_its_file(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = refused_card(cx, "binary");
    let view = shell.read_with(&cx, |shell, _| {
        shell
            .quick_look
            .as_ref()
            .expect("the card is open")
            .view
            .clone()
    });
    cx.update(|_, cx| view.update(cx, |ql, cx| ql.activate(Hit::OpenWith, cx)));
    draw(&mut cx);
    let snapshots: Vec<Json> = sent(&mut requests, "menuaction")
        .into_iter()
        .filter(|line| line.get("op").and_then(Json::as_str) == Some("snapshot"))
        .collect();
    assert_eq!(
        snapshots.len(),
        1,
        "Open With snapshots the file under the card, as the row menu's Open With does"
    );
    // The snapshot carries the row's index in the pane's listing, never its path, so the path is checked on the pane.
    let (id, listing, path) = shell.read_with(&cx, |shell, _| {
        let pane = shell.panes[0].as_ref().expect("the pane is open");
        (
            shell.open_with.as_ref().expect("the chooser opened").id,
            pane.pane.held.listing,
            crate::navigation::history::join(pane.pane.path(), NAME),
        )
    });
    assert_eq!(
        path, "/files/unsupported.flea-unknown",
        "the file under the card"
    );
    let snapshot = &snapshots[0];
    assert_eq!(snapshot.get("id").and_then(Json::as_f64), Some(id as f64));
    assert_eq!(
        snapshot.get("listing").and_then(Json::as_f64),
        Some(listing as f64),
        "the snapshot names the pane's own listing"
    );
    assert_eq!(
        snapshot
            .get("rows")
            .and_then(Json::as_array)
            .map(|rows| rows.iter().filter_map(Json::as_f64).collect::<Vec<f64>>()),
        Some(vec![1.]),
        "the snapshot names the one row, at the file's index"
    );
    assert_eq!(snapshot.get("cursor").and_then(Json::as_f64), Some(1.));
    let catalog = crate::g2::open_with_properties::tests::english();
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell
            .open_with
            .as_ref()
            .map(|open| open.card.card(&catalog).title)),
        Some("Open unsupported.flea-unknown With".to_owned()),
        "the chooser names the file"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn tab_then_return_on_the_calm_card_opens_the_chooser_through_the_keys(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = refused_card(cx, "binary");
    let focused = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell
                .quick_look
                .as_ref()
                .expect("the card is open")
                .view
                .read(cx)
                .focused
        })
    };
    assert_eq!(
        focused(&shell, &mut cx),
        None,
        "the card opens with no control focused"
    );
    press(&mut cx, "tab");
    assert_eq!(
        focused(&shell, &mut cx),
        Some(Hit::OpenWith),
        "Tab walks to the card's one action, Open With"
    );
    assert!(
        shell.read_with(&cx, |shell, _| shell.open_with.is_none()),
        "Tab alone opens nothing"
    );
    press(&mut cx, "return");
    assert!(
        shell.read_with(&cx, |shell, _| shell.open_with.is_some()),
        "Return on the focused Open With opens the chooser"
    );
    assert_eq!(
        sent(&mut requests, "menuaction")
            .iter()
            .filter(|line| line.get("op").and_then(Json::as_str) == Some("snapshot"))
            .count(),
        1,
        "the keyed Open With sends one snapshot"
    );
    close(&shell, &mut cx);
}

// EY-341: an office file Flea cannot convert draws ql-unsupported's calm card, while a failed conversion keeps its bar.
#[gpui::test]
fn an_unsupported_office_file_draws_the_calm_card(cx: &mut TestAppContext) {
    for (reply, expected) in [
        (
            r#""state":"failed","err":"LibreOffice is not installed on this box.","unavailable":true"#,
            Some(Body::CannotShow {
                sentence: "This file cannot be previewed.".into(),
                error: false,
                controls: Vec::new(),
            }),
        ),
        (r#""state":"failed","err":"convert failed""#, None),
    ] {
        let (shell, mut cx, mut requests) = opened(cx);
        land(
            &shell,
            &mut cx,
            "/files",
            vec![row("alpha", true), file("letter.odt", "x-office-document")],
            1,
        );
        set_cursor(&shell, &mut cx, 1);
        // The office view's PDF renderer starts no thread, so no reply reaches the scheduler from outside it.
        crate::g2::doc_preview::render::without_threads(|| press(&mut cx, "space"));
        let ask = sent(&mut requests, "officepdf");
        let id = ask
            .last()
            .and_then(|doc| doc.get("id"))
            .and_then(Json::as_f64)
            .expect("the office file asks for its pages") as u64;
        answer(
            &shell,
            &mut cx,
            format!(r#"{{"t":"officepdf","id":{id},{reply}}}"#),
        );
        assert_eq!(calm(&shell, &mut cx), expected, "{reply}");
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn open_with_on_a_held_refusal_cannot_dispatch_for_the_incoming_picture(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file(NAME, "text-plain"), file("waiting.png", "image-png")],
        2,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let asks = sent(&mut requests, "code");
    answer(&shell, &mut cx, refused(token(&asks[0]), "binary"));
    let button = cx
        .debug_bounds("pv1-open-with")
        .expect("live refusal button is visible");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.open_with.is_some()));
    assert!(sent(&mut requests, "menuaction")
        .iter()
        .any(|ask| ask.get("op").and_then(Json::as_str) == Some("snapshot")));
    press(&mut cx, "escape");
    assert!(shell.read_with(&cx, |shell, _| shell.open_with.is_none()));
    assert!(cx.debug_bounds("pv1-open-with").is_some());

    press(&mut cx, "down");
    let asks = sent(&mut requests, "meta");
    assert_eq!(asks[0].get("row").and_then(Json::as_f64), Some(1.));
    cx.advance_clock(std::time::Duration::from_millis(200));
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-card-held").is_some());
    let button = cx
        .debug_bounds("pv1-open-with")
        .expect("held button is visible");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.open_with.is_none()));
    assert!(sent(&mut requests, "menuaction").is_empty());
    close(&shell, &mut cx);
}
