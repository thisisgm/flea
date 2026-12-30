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
    let event = ScrollEvent {
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    };
    state.wheel(&event, (at, None), false);
}

fn stroke(state: &mut Scrolling, phase: TouchPhase, y: f32, at: Instant, stamp: u32) {
    let event = ScrollEvent {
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

#[test]
fn a_notch_behind_the_frame_clock_never_moves_motion_back() {
    let mut state = track();
    let start = Instant::now();
    notch(&mut state, start);
    // The compositor's frame clock runs ahead of the event the next notch carries.
    let frame = start + ms(16.);
    state.advance(frame, false);
    notch(&mut state, start + ms(10.));
    assert_eq!(
        state.input.motion_at,
        Some(frame),
        "a retarget never pulls motion back past a drawn frame"
    );
    state.advance(start + ms(20.), false);
    let glide = state.input.glide.expect("the retarget glides");
    assert_eq!(
        glide.elapsed, 4.,
        "the next frame runs 4 ms past the drawn one, never 10 ms back to the event"
    );
}

#[test]
fn a_stroke_event_closes_the_follow_to_its_own_time_first() {
    let mut state = track();
    let start = Instant::now();
    stroke(&mut state, TouchPhase::Started, 0., start, 100);
    stroke(&mut state, TouchPhase::Moved, -10., start + ms(8.), 108);
    assert_ne!(state.input.kinetic.lag(), 0.);
    let before = state.input.frame.unwrap().scroll;
    // No frame is drawn between the events, so the follow closes over the 8 ms before the second one lands.
    stroke(&mut state, TouchPhase::Moved, -10., start + ms(16.), 116);
    let after = state.input.frame.unwrap().scroll;
    let lag = state.input.kinetic.lag();
    assert!(
        (lag - f64::from(before - after)).abs() < 1e-3,
        "the new lag is this event's own step {}, never the old lag on top: {lag}",
        before - after
    );
}

#[test]
fn a_batched_stroke_keeps_its_device_spacing_for_the_tail() {
    let fling = |stamped: bool, spaced: bool| {
        let mut state = track();
        let start = Instant::now();
        let events = [
            (0, TouchPhase::Started, 0.),
            (8, TouchPhase::Moved, -2.),
            (16, TouchPhase::Moved, -2.),
            (24, TouchPhase::Moved, -2.),
            (24, TouchPhase::Ended, 0.),
        ];
        for (stamp, phase, y) in events {
            // One socket read hands every event the same arrival time.
            let at = start + ms(if spaced { f64::from(stamp) } else { 0. });
            let event = ScrollEvent {
                delta: ScrollDelta::Pixels(point(px(0.), px(y))),
                touch_phase: phase,
                ..Default::default()
            };
            state.wheel(&event, (at, stamped.then_some(5000 + stamp)), false);
        }
        state.input.kinetic.velocity()
    };
    let batched = fling(true, false);
    let spaced = fling(false, true);
    assert!(batched != 0. && batched.abs() < crate::input::scroll::MAX_V_PX_PER_MS);
    assert!(
        (batched - spaced).abs() < 1e-9,
        "stamps 8 ms apart read as {batched}, the same stroke spaced in time as {spaced}"
    );
    let collapsed = fling(false, false);
    assert!(
        collapsed.abs() > 2. * batched.abs(),
        "without stamps one read squeezes the stroke into the span floor: {collapsed}"
    );
}

#[test]
fn page_scroll_columns_moves_one_viewport_per_page() {
    let mut state = track();
    let now = Instant::now();
    let height = state.input.frame.unwrap().viewport();
    let mut positions = Vec::new();
    for pages in [-1., 0.25, -0.5, 1.] {
        let event = ScrollEvent {
            delta: ScrollDelta::Pages(point(0., pages)),
            ..Default::default()
        };
        assert!(state.wheel(&event, (now, None), true));
        positions.push(state.input.frame.unwrap().scroll / height);
    }
    assert_eq!(positions, [1., 0.75, 1.25, 0.25]);
}
