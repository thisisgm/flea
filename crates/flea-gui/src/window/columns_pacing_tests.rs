//! Columns tracks pace on the frame clock: a notch moves on its first frame and a 125 Hz stroke moves on every 240 Hz frame.
use super::*;
use crate::input::{
    pacing::FIRST_STEP_MS,
    scroll::{out_cubic, RETURN_MS},
};
use gpui::{point, px, size, Bounds, ScrollDelta};
use std::time::Duration;

fn track() -> Scrolling {
    let frame = Frame {
        bounds: Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(300.), px(300.)),
        },
        row: 20.,
        lane: 8.,
        content: 200_000.,
        scroll: 0.,
        listing: 1,
        total: 10_000,
        columns: 1,
        cell_width: 292.,
        grow: Default::default(),
        cell_origin: (0., 0.),
    };
    let mut state = Scrolling::default();
    state.prepare("/files", frame, 0);
    state
}

fn notch(state: &mut Scrolling, at: Instant) {
    let event = ScrollWheelEvent {
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    };
    state.wheel(&event, (at, None), false);
}

fn stroke(state: &mut Scrolling, phase: TouchPhase, y: f32, at: Instant, stamp: u32) {
    let event = ScrollWheelEvent {
        delta: ScrollDelta::Pixels(point(px(0.), px(y))),
        touch_phase: phase,
        ..Default::default()
    };
    state.wheel(&event, (at, Some(stamp)), false);
}

fn drawn(state: &Scrolling) -> f32 {
    state.input.drawn(state.input.frame.unwrap().scroll)
}

fn ms(value: f64) -> Duration {
    Duration::from_secs_f64(value / 1000.)
}

#[test]
fn a_notch_moves_on_the_frame_drawn_at_its_own_instant() {
    let mut state = track();
    let now = Instant::now();
    notch(&mut state, now);
    let target = state.input.frame.unwrap().scroll;
    assert_eq!(target, 288.);
    state.advance(now, false);
    let first = drawn(&state);
    let expected = 288. * out_cubic(FIRST_STEP_MS / RETURN_MS) as f32;
    assert!(
        first > 0. && (first - expected).abs() < 0.01,
        "frame 0 draws {first}, one 240 Hz step of OutCubic is {expected}"
    );
}

#[test]
fn a_mid_glide_notch_runs_from_its_own_event() {
    let mut state = track();
    let start = Instant::now();
    notch(&mut state, start);
    for frame in [0., 8., 16.] {
        state.advance(start + ms(frame), false);
    }
    let before = drawn(&state);
    let second = start + ms(20.);
    notch(&mut state, second);
    assert_eq!(state.input.motion_at, Some(second));
    state.advance(start + ms(24.), false);
    let glide = state.input.glide.expect("the retarget glides");
    assert_eq!(
        glide.elapsed, 4.,
        "the retarget runs the 4 ms since its event, never the 8 ms since the last frame"
    );
    assert!(drawn(&state) > before, "the retarget keeps moving forward");
}

#[test]
fn frame_times_alone_decide_every_written_step() {
    let start = Instant::now();
    let run = |frames: &[f64]| {
        let mut state = track();
        notch(&mut state, start);
        frames
            .iter()
            .map(|at| {
                state.advance(start + ms(*at), false);
                drawn(&state)
            })
            .collect::<Vec<_>>()
    };
    let frames: Vec<f64> = (0..40)
        .map(|frame| f64::from(frame) * 1000. / 144.)
        .collect();
    assert_eq!(run(&frames), run(&frames));
    let jittered: Vec<f64> = frames
        .iter()
        .enumerate()
        .map(|(at, ms)| ms + if at % 2 == 0 { 1.5 } else { 0. })
        .collect();
    assert_ne!(
        run(&frames),
        run(&jittered),
        "positions follow the clock each frame passes in"
    );
}

#[test]
fn a_125_hz_stroke_moves_on_every_240_hz_frame_and_settles_on_lift() {
    let mut state = track();
    let start = Instant::now();
    let period = 8.;
    let frame = 1000. / 240.;
    let last = 25;
    let mut events: Vec<(f64, TouchPhase, f32)> = vec![(0., TouchPhase::Started, 0.)];
    events.extend((1..=last).map(|at| (f64::from(at) * period, TouchPhase::Moved, -10.)));
    events.push((f64::from(last + 1) * period, TouchPhase::Ended, 0.));
    let (mut next, mut previous, mut statics, mut steps) = (0, None, 0, 0);
    for index in 0..60 {
        let at = f64::from(index) * frame;
        while next < events.len() && events[next].0 <= at {
            let (when, phase, y) = events[next];
            // The device clock wraps past u32::MAX mid-stroke.
            let stamp = (u32::MAX - 20).wrapping_add(when as u32);
            stroke(&mut state, phase, y, start + ms(when), stamp);
            next += 1;
        }
        state.advance(start + ms(at), false);
        let shown = drawn(&state);
        let active = at > period && at <= f64::from(last) * period;
        if let Some(before) = previous.filter(|_| active) {
            let step: f32 = shown - before;
            assert!(step >= 0., "frame {index} moved back by {step}");
            statics += usize::from(step == 0.);
            steps += 1;
        }
        previous = Some(shown);
    }
    assert!(steps > 40, "the stroke spans {steps} frames");
    assert_eq!(statics, 0, "no 240 Hz frame is static inside the stroke");
    assert_eq!(state.input.kinetic.lag(), 0.);
    assert_eq!(
        drawn(&state),
        state.input.frame.unwrap().scroll,
        "the lift draws the written position at once"
    );
}
