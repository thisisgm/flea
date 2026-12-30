//! List scrolling paces on the frame clock: a notch moves on its first frame and a 125 Hz stroke moves on every 240 Hz frame.
use super::*;
use crate::input::{
    pacing::FIRST_STEP_MS,
    scroll::{out_cubic, RETURN_MS},
};
use gpui::{point, px, ScrollDelta, ScrollEvent, TouchPhase};
use std::time::Duration;

fn wheel(shell: &Entity<Shell>, cx: &mut VisualTestContext, delta: ScrollDelta, phase: TouchPhase) {
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
            let event = ScrollEvent {
                position: frame.bounds.center(),
                delta,
                modifiers: Default::default(),
                touch_phase: phase,
                source: gpui::ScrollSource::Pointer,
            };
            shell.pointer_wheel(0, &event, window, cx);
        })
    });
}

// The drawn position, the written one and the follow's lag.
fn drawn(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (f32, f32, f64) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (
            host.input.drawn(host.pane.scroll_y),
            host.pane.scroll_y,
            host.input.kinetic.lag(),
        )
    })
}

const NOTCH: ScrollDelta = ScrollDelta::Lines(gpui::Point { x: 0., y: -3. });

#[gpui::test]
fn a_list_notch_moves_on_the_frame_drawn_at_its_own_instant(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    let (start, _, _) = drawn(&shell, &mut cx);
    wheel(&shell, &mut cx, NOTCH, TouchPhase::Moved);
    let (_, target, _) = drawn(&shell, &mut cx);
    assert_eq!(target - start, 288.);
    draw(&mut cx);
    let (first, _, _) = drawn(&shell, &mut cx);
    let expected = start + 288. * out_cubic(FIRST_STEP_MS / RETURN_MS) as f32;
    assert!(
        first > start && (first - expected).abs() < 0.01,
        "frame 0 draws {first}, one 240 Hz step of OutCubic is {expected}"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_mid_glide_list_notch_runs_from_its_own_event(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    wheel(&shell, &mut cx, NOTCH, TouchPhase::Moved);
    draw(&mut cx);
    cx.advance_clock(Duration::from_millis(8));
    draw(&mut cx);
    let (before, _, _) = drawn(&shell, &mut cx);
    cx.advance_clock(Duration::from_millis(4));
    wheel(&shell, &mut cx, NOTCH, TouchPhase::Moved);
    let (motion_at, now) = shell.read_with(&cx, |shell, cx| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        (input.motion_at, cx.background_executor().now())
    });
    assert_eq!(motion_at, Some(now), "the retarget runs from its event");
    draw(&mut cx);
    let elapsed = shell.read_with(&cx, |shell, _| {
        let glide = shell.panes[0].as_ref().unwrap().input.glide;
        f64::from(glide.expect("the retarget glides").elapsed)
    });
    assert_eq!(
        elapsed, 0.,
        "the retarget's frame at its own instant runs 0 ms, never the 4 ms back to the last frame"
    );
    assert!(drawn(&shell, &mut cx).0 > before);
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_125_hz_list_stroke_moves_on_every_240_hz_frame(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    let (period, frame) = (8_000_000_u64, 4_166_667_u64);
    let last = 25_u64;
    let mut events = vec![(0, TouchPhase::Started, 0.)];
    events.extend((1..=last).map(|at| (at * period, TouchPhase::Moved, -10.)));
    events.push(((last + 1) * period, TouchPhase::Ended, 0.));
    let (mut clock, mut next, mut previous) = (0_u64, 0, None);
    let (mut statics, mut steps) = (0, 0);
    for index in 0..60_u64 {
        let at = index * frame;
        while next < events.len() && events[next].0 <= at {
            let (when, phase, y) = events[next];
            cx.advance_clock(Duration::from_nanos(when - clock));
            clock = when;
            wheel(
                &shell,
                &mut cx,
                ScrollDelta::Pixels(point(px(0.), px(y))),
                phase,
            );
            next += 1;
        }
        cx.advance_clock(Duration::from_nanos(at - clock));
        clock = at;
        draw(&mut cx);
        let (shown, _, _) = drawn(&shell, &mut cx);
        if let Some(before) = previous.filter(|_| at > period && at <= last * period) {
            let step: f32 = shown - before;
            assert!(step >= 0., "frame {index} moved back by {step}");
            statics += usize::from(step == 0.);
            steps += 1;
        }
        previous = Some(shown);
    }
    assert!(steps > 40, "the stroke spans {steps} frames");
    assert_eq!(statics, 0, "no 240 Hz frame is static inside the stroke");
    let (_, _, lag) = drawn(&shell, &mut cx);
    assert_eq!(lag, 0., "the lift lands the follow at once");
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_list_notch_behind_the_frame_clock_never_moves_motion_back(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    wheel(&shell, &mut cx, NOTCH, TouchPhase::Moved);
    draw(&mut cx);
    cx.advance_clock(Duration::from_millis(8));
    // The compositor stamps the drawn frame ahead of the event it delivers next.
    let ahead = shell.update(&mut cx, |shell, cx| {
        let ahead = cx.background_executor().now() + Duration::from_millis(8);
        shell.panes[0].as_mut().unwrap().input.motion_at = Some(ahead);
        ahead
    });
    cx.advance_clock(Duration::from_millis(4));
    wheel(&shell, &mut cx, NOTCH, TouchPhase::Moved);
    let motion_at = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.motion_at
    });
    assert_eq!(
        motion_at,
        Some(ahead),
        "a retarget never pulls motion back past a drawn frame"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_list_stroke_event_closes_the_follow_to_its_own_time_first(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    let pixels = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
    wheel(&shell, &mut cx, pixels(0.), TouchPhase::Started);
    cx.advance_clock(Duration::from_millis(8));
    wheel(&shell, &mut cx, pixels(-10.), TouchPhase::Moved);
    let (_, before, lag) = drawn(&shell, &mut cx);
    assert_ne!(lag, 0.);
    // No frame is drawn between the events, so the follow closes over the 8 ms before the second one lands.
    cx.advance_clock(Duration::from_millis(8));
    wheel(&shell, &mut cx, pixels(-10.), TouchPhase::Moved);
    let (_, after, lag) = drawn(&shell, &mut cx);
    assert!(
        (lag - f64::from(before - after)).abs() < 0.5,
        "the new lag is this event's own step {}, never the old lag on top: {lag}",
        before - after
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_press_under_a_lagging_list_stroke_takes_the_drawn_row(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines, _) = hundred_k(cx);
    draw(&mut cx);
    let pixels = |y: f32| ScrollDelta::Pixels(point(px(0.), px(y)));
    wheel(&shell, &mut cx, pixels(0.), TouchPhase::Started);
    cx.advance_clock(Duration::from_millis(8));
    wheel(&shell, &mut cx, pixels(-10.), TouchPhase::Moved);
    draw(&mut cx);
    let (shown, written, lag) = drawn(&shell, &mut cx);
    assert_ne!(lag, 0., "the stroke still lags when the press lands");
    // The first point where the drawn and the written position hold different rows sits on a row boundary.
    let (position, row) = shell.read_with(&cx, |shell, _| {
        let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
        let at = |scroll| crate::input::Frame { scroll, ..frame };
        let (top, bottom) = (frame.bounds.top().as_f32(), frame.bounds.bottom().as_f32());
        let x = frame.bounds.center().x;
        (0..((bottom - top) * 4.) as usize)
            .map(|step| point(x, px(top + step as f32 / 4.)))
            .find_map(|position| {
                let row = at(shown).row_at(position)?;
                (at(written).row_at(position)? != row).then_some((position, row))
            })
            .expect("a boundary between the drawn and the written row")
    });
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            let down = gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            };
            shell.pointer_down(0, &down, window, cx);
        })
    });
    let pressed = shell.read_with(&cx, |shell, _| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        input.press.as_ref().map(|press| press.row)
    });
    assert_eq!(pressed, Some(row), "the press takes the row drawn under it");
    close(&shell, &mut cx);
}
