use super::*;
use crate::window::{pane::PaneHost, startup::View};
use gpui::{ScrollDelta, ScrollEvent};
use std::time::Duration;

fn held(host: &mut PaneHost, locale: &crate::window::locale::Snapshot) {
    host.pane.held = Rc::new(crate::list::pane::Held {
        listing: 2,
        total: 40,
        start: 0,
        rows: vec![Default::default(); 40],
    });
    host.changed(locale);
}

// A key press switches GPUI to keyboard modality; a wheel over the list must still scroll it.
fn wheel_after_key(cx: &mut TestAppContext, side: usize) {
    let (backend, _receiver) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell_with(backend, cx);
        held(shell.panes[0].as_mut().unwrap(), &shell.locale);
        if side == 1 {
            let mut host = PaneHost::new("/right".into(), None, 600., &shell.locale);
            let listed = flea::protocol::Reply::Listed {
                path: "/right".into(),
                total: 40,
            };
            host.pane.receive(listed).unwrap();
            let rows = flea::protocol::Reply::Rows {
                start: 0,
                rows: vec![flea::protocol::RowFacts::default(); 40],
                listing: 2,
            };
            host.pane.receive(rows).unwrap();
            shell.panes[1] = Some(host);
            shell.view = View::Dual;
        }
        window.focus(&shell.focus, cx);
        shell
    });
    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked_with_frame();
    let frame = shell.read_with(&cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().input.frame.unwrap()
    });
    let at = point(
        frame.bounds.left() + px(60.),
        frame.bounds.top() + px(frame.row * 2.5),
    );
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert!(
        cx.update(|window, _| window.last_input_was_keyboard()),
        "the key press leaves the window in keyboard modality"
    );
    let before = shell.read_with(&cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.scroll_y
    });
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(gpui::point(0., -1.)),
        ..Default::default()
    });
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(
        crate::input::scroll::RETURN_MS as u64,
    ));
    cx.update(|window, cx| window.run_next_frame_callbacks(cx));
    cx.run_until_parked();
    let after = shell.read_with(&cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.scroll_y
    });
    assert!(
        after > before,
        "a wheel notch after a key press scrolls side {side}: {before} -> {after}"
    );
}

#[gpui::test]
fn list_wheel_scrolls_after_a_key_press(cx: &mut TestAppContext) {
    wheel_after_key(cx, 0);
}

#[gpui::test]
fn dual_pane_wheel_scrolls_after_a_key_press(cx: &mut TestAppContext) {
    wheel_after_key(cx, 1);
}
