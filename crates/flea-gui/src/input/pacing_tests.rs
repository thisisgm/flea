//! The event clock, the span floor and the touchpad follow, on fixed times with no wall clock read.
use super::*;
use crate::input::scroll::{
    lift_velocity, Axis, Kinetic, Limits, Phase, Sample, Wheel, LONE_SPAN_MS, MIN_SPAN_MS,
};
use std::time::Duration;

fn axis() -> Axis {
    Axis {
        at: 1000.,
        limits: Limits {
            min: 0.,
            max: 100_000.,
        },
        size: 600.,
        interactive: true,
    }
}

fn stroke(phase: Phase, pixel: f64) -> Wheel {
    Wheel {
        phase,
        pixel,
        ..Wheel::default()
    }
}

#[test]
fn a_glide_draws_its_first_frame_along_the_curve_and_keeps_its_clock() {
    use crate::input::{
        glided,
        scroll::{out_cubic, RETURN_MS},
        Glide,
    };
    let at = |elapsed: f32| {
        glided(
            Some(Glide {
                from: 0.,
                to: 288.,
                elapsed,
            }),
            288.,
        )
    };
    assert_eq!(at(0.), 288. * out_cubic(FIRST_STEP_MS / RETURN_MS) as f32);
    assert_eq!(at(90.), 288. * out_cubic(0.5) as f32);
}

#[test]
fn stamps_keep_their_spacing_across_a_batch_and_the_u32_wrap() {
    let mut clock = EventClock::default();
    let now = Instant::now();
    let stamps = [u32::MAX - 3, u32::MAX, 1, 5];
    let times: Vec<f64> = stamps
        .iter()
        .map(|stamp| clock.ms(now, Some(*stamp)))
        .collect();
    assert_eq!(times, [0., 3., 5., 9.]);
    // A stamp far behind restarts on the pane clock and never runs backward.
    let later = now + Duration::from_millis(40);
    assert_eq!(clock.ms(later, Some(100_000)), 40.);
    assert_eq!(clock.ms(later, None), 40.);
    assert_eq!(clock.ms(later + Duration::from_millis(2), None), 42.);
}

#[test]
fn a_240_hz_flick_keeps_its_speed_under_the_span_floor() {
    let flick = [
        Sample {
            t: 0.,
            x: 0.,
            y: 0.,
        },
        Sample {
            t: 4.,
            x: 0.,
            y: 12.,
        },
    ];
    let (_, vy) = lift_velocity(&flick, 4.);
    assert_eq!(MIN_SPAN_MS, 4.);
    assert_eq!(vy, 3., "two samples 4 ms apart keep their 3 px/ms");
    let (_, lone) = lift_velocity(&flick[1..], 4.);
    assert_eq!(
        lone,
        12. / LONE_SPAN_MS,
        "a lone sample keeps one 60 Hz frame"
    );
}

#[test]
fn batched_events_keep_their_device_spacing_for_the_tail() {
    let fling = |stamped: bool| {
        let (mut kinetic, mut axis, mut clock) =
            (Kinetic::default(), axis(), EventClock::default());
        let now = Instant::now();
        for (stamp, phase, pixel) in [
            (u32::MAX - 3, Phase::Begin, 0.),
            (0, Phase::Update, 8.),
            (4, Phase::Update, 8.),
            (4, Phase::End, 0.),
        ] {
            let at = clock.ms(now, stamped.then_some(stamp));
            kinetic.wheel(&mut axis, stroke(phase, pixel), at, false);
        }
        kinetic.velocity()
    };
    assert_eq!(fling(true), 5., "40 px over the stamps' 8 ms");
    assert_eq!(
        fling(false),
        crate::input::scroll::MAX_V_PX_PER_MS,
        "one socket read without stamps reads as a near-zero span"
    );
}

#[test]
fn the_follow_closes_within_one_input_period_and_never_overshoots() {
    let mut follow = Follow::new(-10., 8.).expect("a lag");
    assert_eq!(follow.offset(), -10.);
    assert!(follow.advance(4.));
    assert_eq!(follow.offset(), -5.);
    assert!(!follow.advance(5.));
    assert_eq!(follow.offset(), 0.);
    let mut slow = Follow::new(-10., 40.).expect("a lag");
    assert!(
        !slow.advance(FOLLOW_MAX_MS),
        "a slow pad's lag still closes within one 90 Hz period"
    );
    assert!(Follow::new(0., 8.).is_none() && Follow::new(-4., 0.).is_none());
}

#[test]
fn a_lift_lands_the_follow_and_reduced_motion_never_lags() {
    for reduced in [false, true] {
        let (mut kinetic, mut axis) = (Kinetic::default(), axis());
        kinetic.wheel(&mut axis, stroke(Phase::Begin, 0.), 0., reduced);
        kinetic.wheel(&mut axis, stroke(Phase::Update, -4.), 8., reduced);
        assert_eq!(kinetic.lag() != 0., !reduced);
        kinetic.wheel(&mut axis, stroke(Phase::End, 0.), 9., reduced);
        assert_eq!(kinetic.lag(), 0.);
    }
}
