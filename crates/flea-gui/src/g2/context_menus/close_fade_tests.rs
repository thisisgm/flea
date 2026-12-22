//! Closing a live menu returns the covered listing to paint and input on the first frame.
use super::{
    element::PAINTED,
    join_tests::{open, read, ready},
};
use crate::window::root::Root;
use gpui::{point, px, AppContext, MouseButton, TestAppContext, VisualTestContext, WindowHandle};

// The card frames one real draw of the live window painted.
fn painted(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> usize {
    PAINTED.with(|painted| painted.borrow_mut().clear());
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    PAINTED.with(|painted| painted.borrow().len())
}

#[gpui::test]
fn live_menu_closes_and_returns_the_pointer_on_frame_one(cx: &mut TestAppContext) {
    let mut fixture = open(cx);
    let handle = fixture.handle;
    VisualTestContext::from_window(handle.into(), cx).simulate_keystrokes("m");
    ready(cx, &mut fixture);
    assert_eq!(
        painted(cx, handle),
        1,
        "the first open frame paints exactly once"
    );
    let under = handle
        .update(cx, |root, _, cx| {
            let menu = root.shell.read(cx).menu.menu.clone();
            let menu = menu.borrow();
            let card = menu.card.as_ref().expect("the open card");
            point(
                px(card.frame.x + card.frame.w / 2.),
                px(card.frame.y + card.frame.h / 2.),
            )
        })
        .unwrap();
    VisualTestContext::from_window(handle.into(), cx).simulate_keystrokes("escape");
    assert_eq!(read(cx, handle, "contextMenuVisible").stdout, "false\n");
    assert_eq!(
        painted(cx, handle),
        0,
        "the first closed frame paints no card"
    );
    VisualTestContext::from_window(handle.into(), cx).simulate_mouse_down(
        under,
        MouseButton::Right,
        Default::default(),
    );
    ready(cx, &mut fixture);
    assert_eq!(read(cx, handle, "contextMenuVisible").stdout, "true\n");
    VisualTestContext::from_window(handle.into(), cx).simulate_keystrokes("escape");
    assert_eq!(
        painted(cx, handle),
        0,
        "the reopened card closes on frame one"
    );
}
