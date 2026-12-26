//! Commander's pane arrows with Trash over one Dual pane: Alt reaches it and leaves it, Ctrl from the other pane closes it.
use super::join_r5_tests::right_pane;
use super::join_tests::{draw, opened, root, shell};
use crate::{list::bench::real_cx, window::root::Root};
use flea::jsondoc::Json;
use gpui::{TestAppContext, WindowHandle};

// Trash over the left pane, /right in the other one.
fn covered(cx: &mut TestAppContext) -> WindowHandle<Root> {
    let window = root(cx);
    opened(cx, window);
    shell(cx, window, |shell, window, cx| {
        right_pane(shell);
        let keys = Json::Obj(vec![("keys".into(), Json::Str("commander".into()))]);
        shell.change_settings(keys, window, cx);
    });
    draw(cx, window);
    window
}

// The active side, and which list has the keyboard.
fn at(cx: &mut TestAppContext, window: WindowHandle<Root>) -> (usize, &'static str) {
    draw(cx, window);
    shell(cx, window, |shell, window, cx| {
        let trash = shell.trash.as_ref().unwrap().pane.read(cx);
        let stop = match trash.focus.contains_focused(window, cx) {
            true if trash.on_restore() || trash.empty_focused() => "strip",
            true => "trash",
            false if shell.focus.is_focused(window) => "list",
            false => "",
        };
        (shell.focus_side, stop)
    })
}

#[test]
fn alt_arrows_reach_and_leave_a_pane_that_shows_trash() {
    let mut cx = real_cx();
    let window = covered(&mut cx);
    for (key, want) in [
        ("alt-right", (1, "list")),
        ("alt-right", (1, "list")),
        ("alt-left", (0, "trash")),
        ("alt-left", (0, "trash")),
        ("alt-right", (1, "list")),
    ] {
        cx.simulate_keystrokes(window.into(), key);
        assert_eq!(at(&mut cx, window), want, "{key}");
        let open = shell(&mut cx, window, |shell, _, cx| shell.trash_opened(cx));
        assert!(open, "{key} leaves Trash open");
    }
}

#[test]
fn ctrl_arrows_close_the_other_panes_trash_and_stay_quiet_inside_it() {
    let mut cx = real_cx();
    let window = covered(&mut cx);
    let places = |cx: &mut TestAppContext| {
        shell(cx, window, |shell, _, cx| {
            let place = |side: usize| shell.panes[side].as_ref().unwrap().pane.place().to_owned();
            (place(0), place(1), shell.trash_opened(cx))
        })
    };
    let before = places(&mut cx);
    assert!(before.2);
    for key in ["ctrl-right", "ctrl-left"] {
        cx.simulate_keystrokes(window.into(), key);
        assert_eq!(places(&mut cx), before, "{key} in Trash");
    }
    cx.simulate_keystrokes(window.into(), "alt-right");
    cx.simulate_keystrokes(window.into(), "ctrl-left");
    assert_eq!(at(&mut cx, window), (1, "list"));
    let after = places(&mut cx);
    assert_eq!(after, ("/right".into(), "/right".into(), false));
}
