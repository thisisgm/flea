use super::draw_flash_tests::LiveFlash;
use crate::list::bench::real_cx;
use gpui::{point, px, size, Bounds, Modifiers, MouseButton, Pixels, VisualTestContext};
use std::time::Duration;

pub(super) fn advance(visual: &mut VisualTestContext, ms: u64) {
    visual.executor().advance_clock(Duration::from_millis(ms));
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    visual.run_until_parked();
}

fn frame(visual: &mut VisualTestContext) -> Bounds<Pixels> {
    visual
        .debug_bounds("op2-flash-frame")
        .expect("the frame is drawn")
}

#[test]
fn flash_press_and_release_show_final_wash_without_moving_the_fill() {
    for reduced in [false, true] {
        let mut cx = real_cx();
        cx.update(|cx| cx.set_reduce_motion(reduced));
        let window = cx.open_window(size(px(1100.), px(700.)), |_, _| {
            LiveFlash::live_flash_action()
        });
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        advance(&mut visual, 0);
        let action = visual.debug_bounds("op2-flash-action").unwrap();
        let rest = frame(&mut visual);
        let press = "op2-flash-wash-press";
        visual.simulate_mouse_move(action.center(), None, Modifiers::none());
        visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
        advance(&mut visual, 0);
        assert_eq!(frame(&mut visual), rest);
        assert!(visual.debug_bounds(press).is_some());

        let outside = point(px(20.), px(20.));
        visual.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
        advance(&mut visual, 0);
        assert_eq!(frame(&mut visual), rest);
        assert!(visual.debug_bounds(press).is_none());
        visual.simulate_mouse_move(action.center(), Some(MouseButton::Left), Modifiers::none());
        advance(&mut visual, 0);
        assert_eq!(frame(&mut visual), rest);
        assert!(visual.debug_bounds(press).is_some());
        visual.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
        advance(&mut visual, 0);
        assert_eq!(frame(&mut visual), rest);
        assert!(visual.debug_bounds(press).is_none());
    }
}

#[test]
fn r7_capture_loss_cancels_press_ownership() {
    for loss in ["blur", "pointer", "escape"] {
        let mut cx = real_cx();
        let window = cx.open_window(size(px(1100.), px(700.)), |_, _| LiveFlash::two_fitting());
        let mut visual = VisualTestContext::from_window(window.into(), &cx);
        visual.update(|window, _| window.activate_window());
        visual.run_until_parked();
        assert!(
            visual.update(|window, _| window.is_window_active()),
            "the blur fixture starts active"
        );
        let drive = visual.debug_bounds("op2-flash-drive-0").unwrap();
        visual.simulate_click(drive.center(), Modifiers::none());
        let action = visual.debug_bounds("op2-flash-action").unwrap();
        visual.simulate_mouse_move(action.center(), None, Modifiers::none());
        visual.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
        visual.run_until_parked();
        match loss {
            "blur" => visual.deactivate_window(),
            "escape" => visual.simulate_keystrokes("escape"),
            _ => visual.simulate_mouse_move(action.center(), None, Modifiers::none()),
        }
        window
            .update(&mut cx, |live, _, _| {
                assert!(
                    !live.flash.view(&live.i18n).step.action_pressed,
                    "capture loss clears the model's paint state ({loss})"
                );
            })
            .unwrap();
        visual.simulate_mouse_up(action.center(), MouseButton::Left, Modifiers::none());
        window
            .update(&mut cx, |live, _, _| {
                assert!(
                    live.sends().is_empty(),
                    "a release after capture loss never flashes"
                );
            })
            .unwrap();
    }
}
