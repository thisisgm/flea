use super::*;

/// Deactivation cancels a live drag even when the shell root holds no focus.
#[gpui::test]
fn deactivation_without_root_focus_cancels_the_drag(cx: &mut TestAppContext) {
    let (entity, mut cx) = dual_window(cx, true);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (left, middle) = divider_at(&entity, &mut cx);
    let at = point(px(left + 4.), px(middle));
    let to = point(px(left + 104.), px(middle));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    let (focused, live, before) = cx.update(|window, cx| {
        let shell = entity.read(cx);
        (
            shell.focus.is_focused(window),
            shell.dual_drag.is_some_and(|drag| drag.live()),
            shell.launch.settings.split,
        )
    });
    assert!(!focused, "the shell root holds no focus in this case");
    assert!(live, "the travel is live before deactivation");
    cx.deactivate_window();
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let (live_after, after) = cx.update(|_, cx| {
        let shell = entity.read(cx);
        (shell.dual_drag.is_some(), shell.launch.settings.split)
    });
    assert!(
        !live_after,
        "deactivation without root focus left the drag live"
    );
    assert_eq!(
        after, before,
        "a drag deactivated without root focus wrote a leaf"
    );
}

/// Activation mid-drag keeps the drag: a press on an inactive window, then focus arrives, still commits.
#[gpui::test]
fn activation_mid_drag_keeps_the_drag(cx: &mut TestAppContext) {
    let (entity, mut cx) = dual_window(cx, true);
    let active_at_start = cx.update(|window, _| window.is_window_active());
    let (left, middle) = divider_at(&entity, &mut cx);
    let at = point(px(left + 4.), px(middle));
    let to = point(px(left + 104.), px(middle));
    let before = sent(&entity, &mut cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (active, live) = cx.update(|window, cx| {
        let shell = entity.read(cx);
        (
            window.is_window_active(),
            shell.dual_drag.is_some_and(|drag| drag.live()),
        )
    });
    assert!(
        !active_at_start && active,
        "the window must activate mid-drag"
    );
    assert!(live, "activation cancelled a live drag");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        sent(&entity, &mut cx) - before,
        1,
        "the release after activation did not write one leaf"
    );
}

/// Leaving Dual mid-drag cancels the drag, so the release writes no split.
#[gpui::test]
fn leaving_dual_mid_drag_writes_no_leaf(cx: &mut TestAppContext) {
    let (entity, mut cx) = dual_window(cx, false);
    let (left, middle) = divider_at(&entity, &mut cx);
    let at = point(px(left), px(middle));
    let to = point(px(left + 100.), px(middle));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    let (live, before) = cx.update(|_, cx| {
        let shell = entity.read(cx);
        (
            shell.dual_drag.is_some_and(|drag| drag.live()),
            shell.launch.settings.split,
        )
    });
    assert!(live, "the travel is live before the view leaves Dual");
    cx.update(|window, cx| entity.update(cx, |shell, cx| shell.set_view(View::List, window, cx)));
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let after = cx.update(|_, cx| entity.read(cx).launch.settings.split);
    assert_eq!(
        after, before,
        "a drag whose divider left with Dual wrote a leaf"
    );
}

/// EY-258: after a drag, a double click on the moved divider restores the equal split.
#[gpui::test]
fn double_click_on_the_moved_divider_restores_equal_panes(cx: &mut TestAppContext) {
    let (entity, mut cx) = dual_window(cx, false);
    let (left, middle) = divider_at(&entity, &mut cx);
    let equal = cx.update(|window, cx| entity.read(cx).geometry(window).panes[0].width);
    let at = point(px(left + 4.), px(middle));
    let to = point(px(left + 104.), px(middle));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let widened = cx.update(|window, cx| entity.read(cx).geometry(window).panes[0].width);
    assert!(
        (widened - equal - 100.).abs() < 1.,
        "the drag widened {equal} to {widened}"
    );
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::none(),
            click_count,
        });
        cx.run_until_parked();
    }
    let (split, reset) = cx.update(|window, cx| {
        let shell = entity.read(cx);
        (
            shell.launch.settings.split,
            shell.geometry(window).panes[0].width,
        )
    });
    assert_eq!(split, 0.5, "the double click left split {split}");
    assert!(
        (reset - equal).abs() < 0.5,
        "the double click left the left pane {reset}, not {equal}"
    );
}
