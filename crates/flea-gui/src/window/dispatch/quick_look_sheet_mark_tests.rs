//! A sheet turn holds the reading mark like a new subject and clears it on the frame the sheet's first screen draws.
use super::super::preview_tests::{answer, body, close, draw, opened, sent, token, Lines};
use super::super::test_shell::land;
use super::{open_workbook, rows, sheet};
use crate::{
    backend::Event as BackendEvent,
    feedback::delay::SHOW_AFTER_MS,
    g2::quick_look_overlay::{doc::View, Body, Hit},
    state::Shell,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::time::Duration;

// The reply to the sheet table's code ask in flight, carrying `lines`.
fn sheet_reply(requests: &mut Lines, lines: &[&str]) -> String {
    let ask = sent(requests, "code");
    let token = token(ask.last().expect("the sheet asks for its lines"));
    let body: Vec<String> = lines.iter().map(|l| format!(r#"[0,"{l}"]"#)).collect();
    format!(
        r#"{{"t":"code","token":{token},"slot":"look","state":"plain","first":1,"total":{n},"records":{n},"firstRecord":1,"lines":[{}]}}"#,
        body.join(","),
        n = lines.len()
    )
}

fn answer_sheet(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    requests: &mut Lines,
    lines: &[&str],
) {
    let reply = sheet_reply(requests, lines);
    answer(shell, cx, reply);
}

// Only the frame the parse's own notify draws, as on a real display, where nothing redraws after it.
fn answer_sheet_one_frame(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    requests: &mut Lines,
    lines: &[&str],
) {
    let reply = sheet_reply(requests, lines);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, BackendEvent::Producer(reply), window, cx)
        })
    });
    cx.run_until_parked_with_frame();
}

// The sheet table's drawn body rows in the last frame.
fn drawn_rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    match body(shell, cx) {
        Some(Body::Doc(doc)) => match &doc.view {
            View::Office(office) => cx.read(|cx| office.read(cx).table.read(cx).rows.len()),
            _ => panic!("a workbook mounts the office view"),
        },
        other => panic!("no mounted view: {other:?}"),
    }
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.advance_clock(Duration::from_millis(ms));
    draw(cx);
}

fn mark(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("pv1-waiting").is_some()
}

// S12C-3: ] and a ring word turn the sheet; no mark inside the hold, the mark while the sheet is out, none once it draws.
#[gpui::test]
fn a_turned_sheet_clears_the_reading_mark_on_the_frame_its_rows_draw(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(&shell, &mut cx, "/files", rows(), 1);
    crate::g2::doc_preview::render::without_threads(|| {
        open_workbook(&shell, &mut cx, &mut requests, 1, &["First", "Second"]);
    });
    answer_sheet(&shell, &mut cx, &mut requests, &["a,b", "1,2"]);
    wait(&mut cx, SHOW_AFTER_MS + 50);
    assert_eq!(sheet(&shell, &mut cx), (0, 2));
    assert!(drawn_rows(&shell, &mut cx) > 0, "First's rows draw");
    assert!(!mark(&mut cx), "a drawn sheet draws no mark");

    cx.simulate_keystrokes("]");
    draw(&mut cx);
    assert_eq!(sheet(&shell, &mut cx), (1, 2), "] turns to Second");
    assert!(!mark(&mut cx), "nothing flashes inside the turn's hold");
    wait(&mut cx, SHOW_AFTER_MS + 50);
    assert!(
        mark(&mut cx),
        "a sheet still out past the hold draws the mark"
    );
    // Once drawn, the mark stays for its minimum; past it the answer's own frame clears it.
    wait(&mut cx, crate::pane::swap::MIN_SHOW_MS);
    answer_sheet_one_frame(&shell, &mut cx, &mut requests, &["x,y", "3,4", "5,6"]);
    assert!(drawn_rows(&shell, &mut cx) > 0, "Second's rows draw");
    assert!(
        !mark(&mut cx),
        "the frame that draws Second's rows draws no mark"
    );

    let look = shell.read_with(&cx, |shell, _| {
        shell.quick_look.as_ref().unwrap().view.clone()
    });
    cx.update(|_, cx| look.update(cx, |look, cx| look.activate(Hit::Word(0), cx)));
    draw(&mut cx);
    assert_eq!(
        sheet(&shell, &mut cx),
        (0, 2),
        "the ring word First turns back"
    );
    assert!(!mark(&mut cx), "nothing flashes inside the word's hold");
    answer_sheet(&shell, &mut cx, &mut requests, &["a,b", "1,2"]);
    assert!(drawn_rows(&shell, &mut cx) > 0, "First's rows draw again");
    wait(&mut cx, SHOW_AFTER_MS + 50);
    assert!(
        !mark(&mut cx),
        "a sheet that drew inside the hold never draws the mark"
    );
    close(&shell, &mut cx);
}
