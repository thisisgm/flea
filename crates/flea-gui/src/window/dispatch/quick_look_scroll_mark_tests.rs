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
use gpui::{point, Entity, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext};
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
    cx.executor().advance_clock(Duration::from_millis(ms));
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
        cx.simulate_event(ScrollWheelEvent {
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
    let (shell, cx, mut requests) = opened(cx);
    let code = open_long_text(&shell, cx, &mut requests);
    wait(cx, SHOW_AFTER_MS + 50);
    assert!(!mark(cx), "an answered text draws no mark");
    scroll_past_the_held_lines(cx, &code);
    assert!(!mark(cx), "the frame after the scroll draws no mark");
    wait(cx, SHOW_AFTER_MS + 50);
    assert!(
        !mark(cx),
        "lines still out past a hold draw no mark over an open file"
    );
    // The ask out answers first; when the scroll left its window, the view asks again from where it is.
    for _ in 0..2 {
        if cx.read(|cx| code.read(cx).first_screen()) {
            break;
        }
        answer(&shell, cx, reply(&mut requests));
        assert!(!mark(cx), "no mark while the answers land");
    }
    assert!(
        cx.read(|cx| code.read(cx).first_screen()),
        "the asked lines land"
    );
    assert!(!mark(cx), "and no mark after they land");
    close(&shell, cx);
}

// Inside the first hold: the answer landed, so the hold's end finds a scroll's ask out and still draws nothing.
#[gpui::test]
fn a_scroll_inside_the_first_hold_draws_no_mark_when_the_hold_ends(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    let code = open_long_text(&shell, cx, &mut requests);
    wait(cx, 100);
    scroll_past_the_held_lines(cx, &code);
    assert!(!mark(cx), "no mark inside the hold");
    wait(cx, SHOW_AFTER_MS);
    assert!(
        !mark(cx),
        "the hold of an answered text never draws the mark for a scroll"
    );
    close(&shell, cx);
}
