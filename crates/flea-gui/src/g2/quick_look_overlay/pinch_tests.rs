//! Pinch and wheel zoom arithmetic.
use super::{scaled, QuickLook};
use flea::ui_logic_preview_core::keys::{ZOOM_MAX, ZOOM_MIN};
use gpui::{point, px, Entity, Pixels, Point, TestAppContext, VisualTestContext};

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

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn assert_raw_fit_after(
    cx: &mut TestAppContext,
    gesture: impl FnOnce(&Entity<QuickLook>, &mut VisualTestContext, Point<Pixels>),
) {
    use crate::g2::quick_look_overlay::{Body, Subject};
    use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
    use std::sync::Arc;

    const CAPTION: &str = "Embedded JPEG preview";
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    look.update(&mut cx, |look, cx| {
        look.manual_raster = true;
        look.open(
            Subject {
                name: "camera.dng".into(),
                hidden: false,
                icon: "image-raw".into(),
                mode: 0o100644,
                state: State::Image,
                shape: Shape::unknown(State::Image),
                body: Body::Raw {
                    path: "/raw-zoom-test/embedded.jpg".into(),
                    w: 3000.,
                    h: 2000.,
                    caption: CAPTION.into(),
                },
            },
            true,
            cx,
        );
    });
    draw(&mut cx);
    look.update(&mut cx, |look, cx| {
        let image = crate::image_frame::still(image::RgbaImage::new(30, 20));
        let profile = super::super::backdrop::analyze(&image);
        look.land_raster(Arc::new(image), profile, true, None, cx);
    });
    draw(&mut cx);

    let initial = cx.debug_bounds("pv1-picture").expect("the fitted RAW");
    let caption = cx.debug_bounds(CAPTION).expect("the RAW caption");
    let target = look.read_with(&cx, |look, _| {
        look.svg.as_ref().expect("the fit request").size
    });
    let at = initial.origin + point(initial.size.width / 2., initial.size.height / 2.);
    gesture(&look, &mut cx, at);
    draw(&mut cx);

    look.read_with(&cx, |look, _| {
        assert_eq!(look.zoom, ZOOM_MIN);
        assert!(look.scroll.view.is_none());
        assert_eq!(
            look.svg.as_ref().expect("the restored fit request").size,
            target
        );
    });
    assert_eq!(cx.debug_bounds("pv1-picture"), Some(initial));
    assert_eq!(cx.debug_bounds(CAPTION), Some(caption));
    assert!(cx.debug_bounds("100%").is_none());
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn quick_look_pinch_exact_reversal_restores_raw_fit(cx: &mut TestAppContext) {
    use gpui::TouchPhase::{Ended, Moved, Started};
    assert_raw_fit_after(cx, |look, cx, at| {
        let pinch = |phase, delta| gpui::PinchEvent {
            position: at,
            delta,
            phase,
            modifiers: gpui::Modifiers::default(),
        };
        cx.simulate_event(pinch(Started, 0.));
        cx.simulate_event(pinch(Moved, 3. / 256.));
        assert_eq!(look.read_with(cx, |look, _| look.zoom), 1. + 3. / 256.);
        cx.simulate_event(pinch(Moved, 72. / 256.));
        draw(cx);
        assert!(cx.debug_bounds("129%").is_some());
        cx.simulate_event(pinch(Moved, -75. / 256.));
        cx.simulate_event(pinch(Ended, 0.));
    });
}

#[gpui::test]
fn quick_look_ctrl_wheel_exact_reversal_restores_raw_fit(cx: &mut TestAppContext) {
    assert_raw_fit_after(cx, |look, cx, at| {
        let wheel = |y| gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(y))),
            modifiers: gpui::Modifiers {
                control: true,
                ..Default::default()
            },
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        };
        cx.simulate_event(wheel(24.));
        assert_eq!(look.read_with(cx, |look, _| look.zoom), 1.25_f64.sqrt());
        cx.simulate_event(wheel(24.));
        draw(cx);
        assert_eq!(look.read_with(cx, |look, _| look.zoom), 1.25);
        assert!(cx.debug_bounds("125%").is_some());
        cx.simulate_event(wheel(-48.));
    });
}
