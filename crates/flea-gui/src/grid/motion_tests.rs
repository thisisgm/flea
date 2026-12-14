//! A Grid touchpad flick leaves List's momentum tail, and a press holds it where it is.
use crate::{
    grid::{
        join_tests::{frame, open},
        Shown,
    },
    state::Shell,
    window::startup::View,
};
use gpui::{
    point, px, MouseButton, MouseDownEvent, ScrollDelta, ScrollWheelEvent, TestAppContext,
    TouchPhase, WindowHandle,
};
use std::time::Duration;

fn grid(cx: &mut TestAppContext) -> WindowHandle<Shell> {
    let (handle, _) = open(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::Grid, window, cx)
        })
        .unwrap();
    frame(cx, handle);
    handle
}

fn touch(cx: &mut TestAppContext, handle: WindowHandle<Shell>, phase: TouchPhase, y: f32) {
    handle
        .update(cx, |shell, window, cx| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let event = ScrollWheelEvent {
                position: grid.state.borrow().bounds.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(y))),
                touch_phase: phase,
                ..Default::default()
            };
            shell.wheel(&event, window, cx);
        })
        .unwrap();
}

fn scroll(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> (f32, f32, bool) {
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let grid = host.grid.as_ref().unwrap();
            let max = grid
                .view
                .layout(Shown::All(host.pane.held.total))
                .max_scroll();
            (grid.view.scroll, max, grid.motion.running())
        })
        .unwrap()
}

fn flick(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> f32 {
    touch(cx, handle, TouchPhase::Started, 0.);
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(8));
        touch(cx, handle, TouchPhase::Moved, -8.);
    }
    touch(cx, handle, TouchPhase::Ended, 0.);
    let (lifted, max, running) = scroll(cx, handle);
    assert_eq!(lifted, 32., "the stroke moves the grid one pixel per pixel");
    assert!(max > 400., "the fixture scrolls past the tail, max {max}");
    assert!(running, "the lift leaves a momentum tail");
    lifted
}

#[gpui::test]
fn a_grid_touchpad_flick_coasts_on_the_list_tail(cx: &mut TestAppContext) {
    let handle = grid(cx);
    let lifted = flick(cx, handle);
    let mut last = lifted;
    for _ in 0..400 {
        cx.executor().advance_clock(Duration::from_millis(8));
        frame(cx, handle);
        let (at, _, running) = scroll(cx, handle);
        assert!(at >= last, "the tail never moves back");
        last = at;
        if !running {
            break;
        }
    }
    assert!(
        last > lifted + 50.,
        "the tail coasts past the lift, {lifted} to {last}"
    );
    assert!(!scroll(cx, handle).2, "the tail stops on its own");
}

#[gpui::test]
fn a_grid_press_holds_the_tail(cx: &mut TestAppContext) {
    let handle = grid(cx);
    flick(cx, handle);
    cx.executor().advance_clock(Duration::from_millis(16));
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            let grid = shell.panes[0].as_ref().unwrap().grid.as_ref().unwrap();
            let press = MouseDownEvent {
                button: MouseButton::Left,
                position: grid.state.borrow().bounds.center(),
                click_count: 1,
                ..Default::default()
            };
            shell.grid_press(0, &press, window, cx);
        })
        .unwrap();
    let held = scroll(cx, handle);
    assert!(!held.2, "a press ends the tail");
    cx.executor().advance_clock(Duration::from_millis(16));
    frame(cx, handle);
    assert_eq!(
        scroll(cx, handle).0,
        held.0,
        "the grid stays where it was held"
    );
}

#[gpui::test]
fn parking_the_grid_drops_its_tail(cx: &mut TestAppContext) {
    let handle = grid(cx);
    flick(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let grid = shell.panes[0].as_mut().unwrap().grid.as_mut().unwrap();
            grid.park();
            assert!(!grid.motion.running(), "a parked grid keeps no tail");
        })
        .unwrap();
}

#[gpui::test]
fn a_grid_tail_stops_on_the_frame_it_reaches_an_end(cx: &mut TestAppContext) {
    let handle = grid(cx);
    flick(cx, handle);
    touch(cx, handle, TouchPhase::Started, 0.);
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(8));
        touch(cx, handle, TouchPhase::Moved, 8.);
    }
    touch(cx, handle, TouchPhase::Ended, 0.);
    let (lifted, _, running) = scroll(cx, handle);
    assert_eq!(lifted, 8.);
    assert!(running, "the lift leaves a tail toward the top");
    let mut frames = 0;
    loop {
        cx.executor().advance_clock(Duration::from_millis(8));
        frame(cx, handle);
        frames += 1;
        let (at, _, running) = scroll(cx, handle);
        if at == 0. {
            assert!(!running, "the tail stops on the frame that reaches the top");
            break;
        }
        assert!(running && frames < 20, "the tail reaches the top, at {at}");
    }
}

#[gpui::test]
fn a_grid_frame_stamped_before_the_lift_never_moves_the_tail_clock_back(cx: &mut TestAppContext) {
    let handle = grid(cx);
    let lifted = flick(cx, handle);
    handle
        .update(cx, |shell, _, cx| {
            let lift = cx.background_executor().now();
            let host = shell.panes[0].as_mut().unwrap();
            assert_eq!(host.grid.as_ref().unwrap().motion.at, Some(lift));
            // The compositor presents a frame stamped before the lift it delivered.
            assert!(super::step(host, lift - Duration::from_millis(4)));
            let grid = host.grid.as_ref().unwrap();
            assert_eq!(grid.view.scroll, lifted, "an early frame advances 0");
            assert_eq!(
                grid.motion.at,
                Some(lift),
                "an early frame never pulls the tail clock back"
            );
        })
        .unwrap();
}
