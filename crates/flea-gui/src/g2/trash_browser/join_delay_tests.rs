//! Reading Trash… holds back until the opening has waited `delay::SHOW_AFTER_MS`; a faster answer never draws it.
use super::{
    join_tests::{answer, call, draw, root, shell},
    presentation::Stage,
};
use crate::{feedback::delay::SHOW_AFTER_MS, list::bench::real_cx, pane::swap::CAP_MS};
use gpui::{TestAppContext, WindowHandle};
use std::time::Duration;

const ROW: &str = r#", "total":1,"start":0,"present":["trash:///alpha"],"rows":[{"uri":"trash:///alpha","original":"/private/alpha.txt","identity":"alpha-identity"}]"#;

fn open(cx: &mut TestAppContext) -> WindowHandle<crate::window::root::Root> {
    let window = root(cx);
    shell(cx, window, |shell, window, cx| {
        shell.mount_trash(window, cx);
        shell
            .trash
            .as_ref()
            .unwrap()
            .pane
            .update(cx, |pane, _| pane.monitor_start = None);
        shell.trash_action("openTrash", window, cx);
    });
    window
}

fn step(cx: &mut TestAppContext, window: WindowHandle<crate::window::root::Root>, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    draw(cx, window);
}

// The stage and whether the drawn frame holds Reading Trash….
fn seen(cx: &mut TestAppContext, window: WindowHandle<crate::window::root::Root>) -> (Stage, bool) {
    let stage = shell(cx, window, |shell, _, _| {
        shell.trash.as_ref().unwrap().presentation.stage
    });
    let drawn = gpui::VisualTestContext::from_window(window.into(), cx)
        .debug_bounds("trash-empty-line")
        .is_some();
    (stage, drawn)
}

#[test]
fn a_trash_that_answers_inside_the_delay_never_draws_reading_trash() {
    let mut cx = real_cx();
    let window = open(&mut cx);
    step(&mut cx, window, CAP_MS);
    assert_eq!(seen(&mut cx, window), (Stage::Loading, false));
    step(&mut cx, window, 200);
    assert_eq!(seen(&mut cx, window), (Stage::Loading, false));
    answer(&mut cx, window, "list", ROW);
    answer(&mut cx, window, "summary", r#", "bytes":6,"partial":false"#);
    draw(&mut cx, window);
    assert_eq!(seen(&mut cx, window), (Stage::Ready, false));
    assert!(
        !call(&mut cx, window, "trashRowCentre", &["0"]).is_empty(),
        "rows that land before the delay wait for no minimum"
    );
}

#[test]
fn reading_trash_draws_at_the_delay_and_never_before() {
    let mut cx = real_cx();
    let window = open(&mut cx);
    step(&mut cx, window, SHOW_AFTER_MS - 1);
    assert_eq!(seen(&mut cx, window), (Stage::Loading, false));
    step(&mut cx, window, 1);
    assert_eq!(seen(&mut cx, window), (Stage::Loading, true));
}
