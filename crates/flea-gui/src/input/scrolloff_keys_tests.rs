//! B95: Up and Down from a cursor inside the scrolloff margin keep the List view where it is.
use super::*;
use crate::input::Frame;
use gpui::{Entity, Modifiers, MouseButton, ScrollDelta, ScrollEvent};

fn mounted(cx: &mut TestAppContext) -> (Entity<Shell>, gpui::VisualTestContext) {
    let (backend, _) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let shell = shell_with(backend, cx);
        window.focus(&shell.focus, cx);
        shell
    });
    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked();
    (shell, cx)
}

fn frame(shell: &Entity<Shell>, cx: &mut gpui::VisualTestContext) -> Frame {
    cx.run_until_parked_with_frame();
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().input.frame.unwrap()
    })
}

fn state(shell: &Entity<Shell>, cx: &mut gpui::VisualTestContext) -> (f32, usize) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (host.pane.scroll_y, host.pane.cursor)
    })
}

fn press(shell: &Entity<Shell>, cx: &mut gpui::VisualTestContext, name: &str) -> (f32, usize) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| super::key(shell, name, window, cx)));
    cx.run_until_parked();
    state(shell, cx)
}

// The reporter's steps: a wheel moves the view, a click lands near an edge, then the arrows.
fn wheel_then_click(
    shell: &Entity<Shell>,
    cx: &mut gpui::VisualTestContext,
    from_bottom: usize,
) -> (f32, usize, Frame) {
    let frame = frame(shell, cx);
    let middle = point(frame.bounds.left() + px(60.), frame.bounds.center().y);
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Lines(gpui::point(0., -3.)),
        ..Default::default()
    });
    cx.run_until_parked_with_frame();
    // The notch's glide has landed by the time a person clicks, so the press holds the view where the notch put it.
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().input.glide = None
    });
    let (scroll, _) = state(shell, cx);
    assert!(scroll > 0., "the wheel scrolled the list");
    let last = ((scroll + frame.viewport()) / frame.row).floor() as usize - 1;
    let row = last - from_bottom;
    let at = point(
        frame.bounds.left() + px(60.),
        frame.bounds.top() + px(row as f32 * frame.row - scroll + frame.row / 2.),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked_with_frame();
    let (after, cursor) = state(shell, cx);
    assert_eq!(after, scroll, "a click on a whole row never scrolls");
    assert_eq!(cursor, row, "the click put the cursor on the row it hit");
    (scroll, cursor, frame)
}

#[gpui::test]
fn b95_list_up_after_a_click_inside_the_bottom_margin_keeps_the_view(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx);
    let (scroll, cursor, _) = wheel_then_click(&shell, &mut cx, 1);
    let (after, moved) = press(&shell, &mut cx, "up");
    assert_eq!(moved, cursor - 1);
    assert_eq!(
        after, scroll,
        "Up inside the bottom margin moved the view from {scroll} to {after}"
    );
}

#[gpui::test]
fn b95_list_down_inside_the_bottom_margin_scrolls_by_one_row(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx);
    let (scroll, cursor, frame) = wheel_then_click(&shell, &mut cx, 1);
    let (after, moved) = press(&shell, &mut cx, "down");
    assert_eq!(moved, cursor + 1);
    assert_eq!(
        after,
        scroll + frame.row,
        "Down inside the margin scrolls by the step, not the margin"
    );
}

#[gpui::test]
fn b95_list_down_inside_the_top_margin_keeps_the_view(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx);
    let frame = frame(&shell, &mut cx);
    // A pixel offset that is not on a row boundary must survive to the pixel.
    let scroll = 10. * frame.row + 7.;
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.scroll_to(scroll);
        host.pane.cursor = 11;
    });
    assert_eq!(state(&shell, &mut cx), (scroll, 11));
    for expected in 12..15 {
        let (after, moved) = press(&shell, &mut cx, "down");
        assert_eq!(moved, expected);
        assert_eq!(
            after, scroll,
            "Down from inside the top margin moved the view from {scroll} to {after}"
        );
    }
    let (after, moved) = press(&shell, &mut cx, "up");
    assert_eq!(
        (after, moved),
        (scroll, 13),
        "Up clear of the margin keeps the view"
    );
}

#[gpui::test]
fn b95_list_page_down_inside_the_bottom_margin_keeps_the_plain_reveal(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx);
    let (scroll, _, mut frame) = wheel_then_click(&shell, &mut cx, 1);
    frame.scroll = scroll;
    let (after, moved) = press(&shell, &mut cx, "pagedown");
    assert_eq!(
        after,
        crate::input::scroll::reveal(frame, moved, 3),
        "PageDown from inside the bottom margin lands with its whole context"
    );
}

#[gpui::test]
fn b95_list_page_up_inside_the_top_margin_keeps_the_plain_reveal(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx);
    let mut frame = frame(&shell, &mut cx);
    frame.scroll = 10. * frame.row + 7.;
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.scroll_to(frame.scroll);
        host.pane.cursor = 11;
    });
    let (after, moved) = press(&shell, &mut cx, "pageup");
    assert_eq!(
        after,
        crate::input::scroll::reveal(frame, moved, 3),
        "PageUp from inside the top margin lands with its whole context"
    );
}
