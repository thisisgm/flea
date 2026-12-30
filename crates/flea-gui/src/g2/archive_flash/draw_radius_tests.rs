use super::draw_flash_tests::LiveFlash;
use crate::list::bench::real_cx;
use gpui::{point, px, size, Modifiers, MouseButton, VisualTestContext, WindowHandle};

fn painted_radii(
    visual: &mut VisualTestContext,
    window: WindowHandle<LiveFlash>,
    radius: f32,
    wash: Option<&'static str>,
) {
    visual.run_until_parked_with_frame();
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
            assert_eq!(
                fill.corner_radii,
                gpui::Corners::all(gpui::ScaledPixels(
                    crate::controls::control_radius(radius, crate::controls::Radius::Standard)
                        * scale
                ))
            );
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
                visual.run_until_parked_with_frame();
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
fn live_cancel_and_eject_use_only_the_focused_button_fill() {
    use super::flash::SEL_CURSOR_EDGE;
    for make in [LiveFlash::live_cancel, LiveFlash::done_end] {
        let mut live = make();
        if !live.flash.view(&live.i18n).step.cursor {
            live.flash.move_cursor(1);
        }
        let step = live.flash.view(&live.i18n).step;
        assert!(step.cursor);
        let primary = super::draw::StandIn::action_primary(&step, step.step_action());
        let radius = live.radius;
        let mut cx = real_cx();
        let window = cx.open_window(size(px(1100.), px(700.)), |_, _| live);
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        visual.run_until_parked_with_frame();
        assert!(visual.debug_bounds(SEL_CURSOR_EDGE).is_none());
        let frame = visual.debug_bounds("op2-flash-frame").unwrap();
        let (scale, quads) = crate::presentation::frame_gate::capture(&mut visual);
        let colors = visual.update(|window, cx| {
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            crate::list::Palette::inherited(&window.text_style(), theme).controls
        });
        let paint = crate::controls::button_paint(
            colors,
            flea::ui_logic_file_ops::card::ButtonState {
                primary,
                focused: true,
                ..Default::default()
            },
        );
        crate::presentation::frame_gate::assert_button(
            "Flash step action",
            &quads,
            frame.scale(scale),
            scale,
            radius,
            &paint,
        );
    }
}
