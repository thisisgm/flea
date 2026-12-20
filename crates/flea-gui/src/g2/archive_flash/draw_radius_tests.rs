use super::draw_flash_tests::LiveFlash;
use crate::list::bench::real_cx;
use gpui::{point, px, size, Modifiers, MouseButton, VisualTestContext, WindowHandle};

fn painted_radii(
    visual: &mut VisualTestContext,
    window: WindowHandle<LiveFlash>,
    radius: f32,
    wash: Option<&'static str>,
) {
    let frame = visual.debug_bounds("op2-flash-frame").unwrap();
    if let Some(wash) = wash {
        assert_eq!(visual.debug_bounds(wash), Some(frame));
    }
    window
        .update(visual, |_, window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let fill = quads
                .iter()
                .find(|q| q.bounds == frame.scale(scale) && !q.background.is_transparent())
                .expect("the Flash button paints a fill");
            assert_eq!(fill.border_widths.top.0, 0.);
            let trailing = crate::controls::radius(radius, 5.) * scale;
            assert_eq!(fill.corner_radii.top_right.0, trailing);
            assert_eq!(fill.corner_radii.bottom_right.0, trailing);
            assert_eq!(
                fill.corner_radii.top_left.0,
                fill.corner_radii.bottom_left.0
            );
            assert!(fill.corner_radii.top_left.0 == 0. || fill.corner_radii.top_left.0 == trailing);
        })
        .unwrap();
}

#[test]
fn r7_painted_radii_follow_every_action_state_and_device_scale() {
    for radius in [0., 8.] {
        for scale in [1., 2.] {
            for make in [
                LiveFlash::live_flash_action,
                LiveFlash::live_cancel,
                LiveFlash::failed_end,
                LiveFlash::done_end,
            ] {
                let mut cx = real_cx();
                cx.update(|cx| cx.set_reduce_motion(true));
                let window = cx.open_window(size(px(1100.), px(700.)), |window, _| {
                    window.set_scale_factor(scale);
                    let mut live = make();
                    live.radius = radius;
                    live
                });
                let mut visual = VisualTestContext::from_window(window.into(), &cx);
                visual.run_until_parked();
                let action = ["op2-flash-action", "op2-flash-cancel", "op2-flash-end"]
                    .iter()
                    .find_map(|selector| visual.debug_bounds(selector))
                    .unwrap();
                painted_radii(&mut visual, window, radius, None);
                visual.simulate_mouse_move(action.center(), None, Modifiers::none());
                visual.run_until_parked();
                painted_radii(&mut visual, window, radius, Some("op2-flash-wash-hover"));
                visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
                visual.run_until_parked();
                painted_radii(&mut visual, window, radius, Some("op2-flash-wash-press"));
                visual.simulate_mouse_move(
                    point(px(20.), px(20.)),
                    Some(MouseButton::Left),
                    Modifiers::none(),
                );
                visual.run_until_parked();
                painted_radii(&mut visual, window, radius, None);
                visual.simulate_mouse_move(
                    action.center(),
                    Some(MouseButton::Left),
                    Modifiers::none(),
                );
                visual.run_until_parked();
                painted_radii(&mut visual, window, radius, Some("op2-flash-wash-press"));
                visual.simulate_mouse_up(
                    point(px(-10.), px(-10.)),
                    MouseButton::Left,
                    Modifiers::none(),
                );
                visual.run_until_parked();
                painted_radii(&mut visual, window, radius, None);
            }
        }
    }
}

#[test]
fn live_cancel_and_eject_own_the_only_step_edge() {
    use super::flash::SEL_CURSOR_EDGE;
    for make in [LiveFlash::live_cancel, LiveFlash::done_end] {
        let mut live = make();
        if !live.flash.view(&live.i18n).step.cursor {
            live.flash.move_cursor(1);
        }
        assert!(live.flash.view(&live.i18n).step.cursor);
        let mut cx = real_cx();
        let window = cx.open_window(size(px(1100.), px(700.)), |_, _| live);
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        visual.run_until_parked();
        assert!(visual.debug_bounds(SEL_CURSOR_EDGE).is_none());
        let frame = visual.debug_bounds("op2-flash-frame").unwrap();
        visual.update(|window, _| {
            let scale = window.scale_factor();
            let bounds = frame.scale(scale);
            let edges = window
                .painted_quads()
                .iter()
                .filter(|q| {
                    q.bounds.left() == bounds.left()
                        && q.bounds.size.height == bounds.size.height
                        && q.bounds.size.width.0 == 2. * scale
                })
                .count();
            assert_eq!(edges, 1);
        });
    }
}
