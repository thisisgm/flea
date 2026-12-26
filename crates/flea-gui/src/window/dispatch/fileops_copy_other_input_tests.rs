use super::*;

fn intervening_key(cx: &mut TestAppContext, keys: &str) {
    for shortcut in ["f5", "f6"] {
        let (shell, cx) = open_root_with(cx, r#""keys":"commander","view":"dual""#, None);
        land(&shell, cx, "/files", home(), 1);
        let right = asked_on(&shell, cx, 1);
        land_on(&shell, cx, 1, &right, home(), 4, 1);
        open_folder(&shell, cx, 0, "/left", home());
        open_folder(&shell, cx, 1, "/right", home());
        set_cursor(&shell, cx, 2);
        settle(cx);
        let mut sent = spy(&shell, 0, cx);

        cx.simulate_keystrokes(shortcut);
        frame(cx);
        let id = snapshot_id(&sent());
        cx.simulate_keystrokes(keys);
        frame(cx);
        let before_reply = sent();

        snapshot_ok(&shell, 0, id, cx);
        assert!(card(&shell, 0, cx).is_none(), "{shortcut} then {keys}");
        assert!(closed_snapshot(&before_reply, id), "{before_reply:?}");
        assert!(!closed_snapshot(&sent(), id), "late reply is ignored");
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn commander_snapshot_yields_to_escape(cx: &mut TestAppContext) {
    intervening_key(cx, "escape");
}

#[gpui::test]
fn commander_snapshot_yields_to_cursor_movement(cx: &mut TestAppContext) {
    intervening_key(cx, "down");
}

#[gpui::test]
fn commander_snapshot_yields_to_filter(cx: &mut TestAppContext) {
    intervening_key(cx, "/ n o");
}

#[gpui::test]
fn commander_snapshot_yields_to_jump(cx: &mut TestAppContext) {
    intervening_key(cx, "; t o");
}
