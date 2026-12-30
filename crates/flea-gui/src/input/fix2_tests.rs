use super::*;
use gpui::{Entity, ScrollDelta, ScrollEvent};
use std::time::Duration;

fn wheeled(cx: &mut TestAppContext) -> (Entity<Shell>, gpui::VisualTestContext) {
    let (backend, _) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let shell = shell_with(backend, cx);
        window.focus(&shell.focus, cx);
        shell
    });
    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked_with_frame();
    let frame = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    });
    let at = point(
        frame.bounds.left() + px(60.),
        frame.bounds.top() + px(frame.row * 2.5),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(gpui::point(0., -1.)),
        ..Default::default()
    });
    cx.run_until_parked();
    // The notch's OutCubic glide owns frames until it lands; the hold below starts from the notch.
    cx.run_until_parked_with_frame();
    cx.advance_clock(GLIDE);
    cx.run_until_parked_with_frame();
    let moving = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.moving()
    });
    assert!(!moving);
    (shell, cx)
}

const GLIDE: Duration = Duration::from_millis(crate::input::scroll::RETURN_MS as u64);

#[gpui::test]
fn fix2_hold_deadline_hides_the_scrollbar_without_an_animation(cx: &mut TestAppContext) {
    let (shell, mut cx) = wheeled(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let rest = Duration::from_millis(999) - GLIDE;
    cx.advance_clock(rest);
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        assert_eq!(input.opacity(cx.background_executor().now(), false), 1.);
    });
    assert_eq!(
        cx.update(|window, cx| window.run_next_frame_callbacks(cx)),
        0
    );
    cx.advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        assert_eq!(input.opacity(cx.background_executor().now(), false), 0.);
        assert!(input.moved_at.is_none());
        assert!(input.timer.is_none());
    });
    assert_eq!(
        cx.update(|window, cx| window.run_next_frame_callbacks(cx)),
        0
    );
}

#[gpui::test]
fn fix2_hover_stays_idle_across_the_hold_deadline(cx: &mut TestAppContext) {
    let (shell, mut cx) = wheeled(cx);
    let lane = shell.read_with(&cx, |shell, _| {
        let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
        point(frame.bounds.right() - px(3.), frame.bounds.top() + px(50.))
    });
    cx.simulate_mouse_move(lane, None, Modifiers::none());
    cx.run_until_parked();
    for delay in [0, 1000 - GLIDE.as_millis() as u64, 300, 200] {
        cx.advance_clock(Duration::from_millis(delay));
        cx.run_until_parked();
        shell.read_with(&cx, |shell, cx| {
            let input = &shell.panes[0].as_ref().unwrap().input;
            let now = cx.background_executor().now();
            assert!(input.in_lane);
            assert_eq!(input.opacity(now, false), 1.);
            assert!(!input.animating(now, false));
        });
        assert_eq!(
            cx.update(|window, cx| window.run_next_frame_callbacks(cx)),
            0
        );
    }
}

#[gpui::test]
fn scrollbar_hold_snaps_hidden_at_the_submillisecond_boundary(cx: &mut TestAppContext) {
    let (shell, cx) = wheeled(cx);
    shell.read_with(&cx, |shell, _| {
        let input = &shell.panes[0].as_ref().unwrap().input;
        let start = input.moved_at.unwrap();
        assert!(!input.animating(start + Duration::from_micros(999_999), false));
        for reduced in [false, true] {
            assert_eq!(
                input.opacity(start + Duration::from_micros(999_999), reduced),
                1.
            );
            assert_eq!(
                input.opacity(start + Duration::from_millis(1000), reduced),
                0.
            );
            assert!(!input.animating(start + Duration::from_millis(1000), reduced));
        }
        assert!(!input.animating(start + Duration::from_millis(1300), false));
    });
}
