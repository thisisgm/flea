//! Hover tooltip parity for the Network Share password reveal eye across initial open, resize, and scroll without extra draws.
use super::{clipboard_tests::open, dialog::Focus};
use gpui::{
    point, px, size, Modifiers, Pixels, Point, ScrollDelta, TestAppContext, VisualTestContext,
};
use std::time::Duration;

fn eye_center(
    card: &gpui::Entity<super::view::NetworkView>,
    visual: &VisualTestContext,
) -> Point<Pixels> {
    card.read_with(visual, |view, _| {
        let drawn = view.drawn.borrow();
        let (_, rect) = drawn
            .hits
            .iter()
            .find(|(focus, _)| *focus == Focus::Eye)
            .expect("painted password eye hit rect");
        point(
            px(drawn.origin.0 + rect.x + rect.w / 2.),
            px(drawn.origin.1 + rect.y + rect.h / 2.),
        )
    })
}

#[gpui::test]
fn network_share_password_eye_shows_hover_tooltip(cx: &mut TestAppContext) {
    // Initial open performs only one draw; first hover must trigger the tooltip with zero extra draws.
    let (card, _, mut visual) = open(cx);
    let initial_eye = eye_center(&card, &visual);

    visual.simulate_mouse_move(initial_eye, None, Modifiers::none());
    visual.advance_clock(Duration::from_millis(700));
    visual.run_until_parked_with_frame();
    let tip = visual
        .debug_bounds("flea-tip Show password")
        .expect("first hover after initial open shows Show password tooltip without extra draws");
    assert!(
        tip.size.width > px(0.) && tip.size.height > px(0.),
        "tooltip must have non-zero painted bounds: {tip:?}"
    );

    // Moving off the eye dismisses the tooltip cleanly.
    visual.simulate_mouse_move(point(px(4.), px(4.)), None, Modifiers::none());
    visual.run_until_parked_with_frame();
    assert!(
        visual.debug_bounds("flea-tip Show password").is_none(),
        "tooltip should hide after leaving password eye"
    );

    // Resize shifts the centered card; single redraw must move the tooltip hitbox immediately.
    visual.simulate_resize(size(px(1200.), px(900.)));
    visual.update(|window, cx| window.draw(cx));
    let resized_eye = eye_center(&card, &visual);
    assert!(
        (f32::from(resized_eye.x) - f32::from(initial_eye.x)).abs() > 20.
            || (f32::from(resized_eye.y) - f32::from(initial_eye.y)).abs() > 20.,
        "resize must move eye position ({initial_eye:?} -> {resized_eye:?})"
    );

    // Hovering the stale pre-resize position must NOT show a tooltip.
    visual.simulate_mouse_move(initial_eye, None, Modifiers::none());
    visual.advance_clock(Duration::from_millis(700));
    visual.run_until_parked_with_frame();
    assert!(
        visual.debug_bounds("flea-tip Show password").is_none(),
        "stale pre-resize eye position must not show tooltip"
    );

    // Hovering the new post-resize eye position works on the first move.
    visual.simulate_mouse_move(resized_eye, None, Modifiers::none());
    visual.advance_clock(Duration::from_millis(700));
    visual.run_until_parked_with_frame();
    let resized_tip = visual
        .debug_bounds("flea-tip Show password")
        .expect("first hover after resize shows tooltip at new eye position");
    assert!(resized_tip.size.width > px(0.) && resized_tip.size.height > px(0.));

    // Leave eye, shrink to a scrollable height where Password/Eye scrolls into view, then scroll again and verify old vs new position.
    visual.simulate_mouse_move(point(px(4.), px(4.)), None, Modifiers::none());
    visual.run_until_parked_with_frame();
    visual.simulate_resize(size(px(640.), px(520.)));
    visual.update(|window, cx| window.draw(cx));
    let scroll_point = point(px(320.), px(260.));
    let scroll_by = |visual: &mut VisualTestContext, dy: f32| {
        visual.simulate_event(gpui::ScrollEvent {
            position: scroll_point,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        visual.update(|window, cx| window.draw(cx));
    };
    scroll_by(&mut visual, -120.);
    let before_scroll = eye_center(&card, &visual);
    scroll_by(&mut visual, 45.);
    let after_scroll = eye_center(&card, &visual);
    assert!(
        (f32::from(after_scroll.y) - f32::from(before_scroll.y)).abs() > 10.,
        "scroll must shift eye vertically ({before_scroll:?} -> {after_scroll:?})"
    );

    visual.simulate_mouse_move(before_scroll, None, Modifiers::none());
    visual.advance_clock(Duration::from_millis(700));
    visual.run_until_parked_with_frame();
    assert!(
        visual.debug_bounds("flea-tip Show password").is_none(),
        "stale pre-scroll eye position must not show tooltip"
    );

    visual.simulate_mouse_move(after_scroll, None, Modifiers::none());
    visual.advance_clock(Duration::from_millis(700));
    visual.run_until_parked_with_frame();
    let scrolled_tip = visual
        .debug_bounds("flea-tip Show password")
        .expect("first hover after scroll shows tooltip at scrolled eye position");
    assert!(scrolled_tip.size.width > px(0.) && scrolled_tip.size.height > px(0.));
}
