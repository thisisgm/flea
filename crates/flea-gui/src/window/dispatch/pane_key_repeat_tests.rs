use super::*;
use std::{cell::Cell, rc::Rc};

#[gpui::test]
fn held_alt_arrows_skip_layout_and_session_when_the_target_list_has_focus(cx: &mut TestAppContext) {
    for (key, side) in [("alt-left", 0), ("alt-right", 1)] {
        let (shell, mut cx) = dual(cx, "commander", ["/left", "/right"], side);
        focused_on(&shell, &mut cx, side);
        cx.run_until_parked();
        let changes = Rc::new(Cell::new(0));
        let heard = Rc::clone(&changes);
        let _watch =
            cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
        // An empty write cache makes a trip through remember_dual observable.
        shell.update(&mut cx, |shell, _| shell.dual_written = None);
        shell.update_in(&mut cx, |shell, window, cx| {
            let event = gpui::KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap(),
                is_held: true,
                prefer_character_input: false,
            };
            shell.key(&event, window, cx);
        });
        assert_eq!(changes.get(), 0, "{key} layout notifications");
        shell.read_with(&cx, |shell, _| {
            assert!(shell.dual_written.is_none(), "{key} session write");
        });
        focused_on(&shell, &mut cx, side);
        quit(&shell, &mut cx);
    }
}
