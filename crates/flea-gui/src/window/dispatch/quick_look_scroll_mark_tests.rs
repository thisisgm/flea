//! #488: scrolling an open Quick Look text past the lines it holds never draws the reading mark while the next lines are asked.
use super::super::preview_tests::{answer, body, close, draw, file, opened, sent, Lines};
use super::super::test_shell::{land, set_cursor};
use crate::{
    feedback::delay::SHOW_AFTER_MS,
    g2::doc_preview::code::CodeView,
    g2::quick_look_overlay::{doc::View, Body},
    state::Shell,
};
use flea::jsondoc::Json;
use gpui::{point, Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use std::time::Duration;

const TOTAL: usize = 5000;

// The reply to the newest code ask, naming every line it asked for.
fn reply(requests: &mut Lines) -> String {
    let asked = sent(requests, "code");
    let ask = asked.last().expect("the view asks for its lines");
    let field = |key: &str| {
        ask.get(key)
            .and_then(Json::as_f64)
            .expect("a numeric field") as usize
    };
    let (token, first, count) = (field("token"), field("first"), field("count"));
    let lines: Vec<String> = (first..first + count)
        .map(|n| format!(r#"[0,"line {n}"]"#))
        .collect();
    format!(
        r#"{{"t":"code","token":{token},"slot":"look","state":"plain","first":{first},"total":{TOTAL},"lines":[{}]}}"#,
        lines.join(",")
    )
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    draw(cx);
}

fn mark(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("pv1-waiting").is_some()
}

// Opens Quick Look on a long text and answers its first screen; returns the mounted code view.
fn open_long_text(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    requests: &mut Lines,
) -> Entity<CodeView> {
    land(shell, cx, "/files", vec![file("long.log", "text-plain")], 1);
    set_cursor(shell, cx, 0);
    cx.simulate_keystrokes("space");
    draw(cx);
    answer(shell, cx, reply(requests));
    let Some(Body::Doc(doc)) = body(shell, cx) else {
        panic!("Quick Look mounts the text view")
    };
    let View::Code(code) = doc.view else {
        panic!("a text file mounts the code view")
    };
    assert!(
        cx.read(|cx| code.read(cx).first_screen()),
        "the first screen is held"
    );
    code
}

// Wheels the card down far enough that the view needs lines it does not hold.
fn scroll_past_the_held_lines(cx: &mut VisualTestContext, code: &Entity<CodeView>) {
    let card = cx.debug_bounds("pv1-doc").expect("the text draws");
    let top = cx.read(|cx| code.read(cx).top);
    for _ in 0..200 {
        cx.simulate_event(ScrollEvent {
            position: card.center(),
            delta: ScrollDelta::Lines(point(0., -3.)),
            ..Default::default()
        });
    }
    draw(cx);
    assert!(
        cx.read(|cx| code.read(cx).top > top),
        "the wheel scrolls the text"
    );
    assert!(
        !cx.read(|cx| code.read(cx).first_screen()),
        "the view now waits on lines it does not hold"
    );
}

// Past the first hold: every wheel step inside an open file stays clear of the mark until the asked lines land.
#[gpui::test]
fn scrolling_an_open_text_never_draws_the_reading_mark(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    let code = open_long_text(&shell, &mut cx, &mut requests);
    wait(&mut cx, SHOW_AFTER_MS + 50);
    assert!(!mark(&mut cx), "an answered text draws no mark");
    scroll_past_the_held_lines(&mut cx, &code);
    assert!(!mark(&mut cx), "the frame after the scroll draws no mark");
    wait(&mut cx, SHOW_AFTER_MS + 50);
    assert!(
        !mark(&mut cx),
        "lines still out past a hold draw no mark over an open file"
    );
    // The ask out answers first; when the scroll left its window, the view asks again from where it is.
    for _ in 0..2 {
        if cx.read(|cx| code.read(cx).first_screen()) {
            break;
        }
        answer(&shell, &mut cx, reply(&mut requests));
        assert!(!mark(&mut cx), "no mark while the answers land");
    }
    assert!(
        cx.read(|cx| code.read(cx).first_screen()),
        "the asked lines land"
    );
    assert!(!mark(&mut cx), "and no mark after they land");
    close(&shell, &mut cx);
}

// end_waiting cancels the first hold on readiness, so an early scroll draws no mark past the original deadline.
#[gpui::test]
fn a_ready_document_cancels_the_first_loading_hold(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    let code = open_long_text(&shell, &mut cx, &mut requests);
    wait(&mut cx, 100);
    scroll_past_the_held_lines(&mut cx, &code);
    assert!(!mark(&mut cx), "no mark inside the hold");
    wait(&mut cx, SHOW_AFTER_MS);
    assert!(
        !mark(&mut cx),
        "the cancelled first hold draws no mark while the scroll's answer is out"
    );
    close(&shell, &mut cx);
}
