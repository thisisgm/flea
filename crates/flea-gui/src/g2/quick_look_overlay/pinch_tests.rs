//! Pinch and wheel zoom arithmetic.
use super::scaled;
use flea::ui_logic_preview_core::keys::{ZOOM_MAX, ZOOM_MIN};

#[test]
fn a_pinch_scales_the_zoom_it_started_from() {
    let mut scale = 1.;
    assert_eq!(scaled(1.5, &mut scale, 1.), 3.);
    assert_eq!(scaled(3., &mut scale, 0.5), 3.75);
}

#[test]
fn a_pinch_reverses_immediately_at_maximum_zoom() {
    let mut scale = 1.;
    assert_eq!(scaled(1., &mut scale, 5.), ZOOM_MAX);
    let next = scaled(ZOOM_MAX, &mut scale, -0.5);
    assert!((next - ZOOM_MAX * 5.5 / 6.).abs() < 1e-9);
}

#[test]
fn a_pinch_reverses_immediately_at_fit() {
    let mut scale = 1.;
    assert_eq!(scaled(2., &mut scale, -0.75), ZOOM_MIN);
    assert_eq!(scaled(ZOOM_MIN, &mut scale, 0.125), 1.5);
}

#[test]
fn a_collapsed_pinch_can_reverse_immediately() {
    let mut scale = 1.;
    assert_eq!(scaled(2., &mut scale, -1.5), ZOOM_MIN);
    assert_eq!(scaled(ZOOM_MIN, &mut scale, 0.25), 1.25);
}

#[test]
fn a_wheel_notch_is_one_key_step_from_the_fit() {
    use super::wheel_factor;
    use gpui::{point, px, ScrollDelta};
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(
        close(wheel_factor(ScrollDelta::Lines(point(0., 3.))), 1.25),
        "a notch up zooms in"
    );
    assert!(
        close(wheel_factor(ScrollDelta::Lines(point(0., -3.))), 0.8),
        "a notch down undoes it"
    );
    assert!(close(
        wheel_factor(ScrollDelta::Pixels(point(px(0.), px(48.)))),
        1.25
    ));
    assert!(
        close(wheel_factor(ScrollDelta::Lines(point(3., 0.))), 1.),
        "a sideways turn does not zoom"
    );
}
