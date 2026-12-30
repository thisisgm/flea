use super::*;

#[gpui::test]
fn copy_to_other_drops_reply_after_tab_switches_pane_in_dual(cx: &mut TestAppContext) {
    let (shell, mut cx) = open_root_with(cx, r#""keys":"commander","view":"dual""#, None);
    land(&shell, &mut cx, "/files", home(), 1);
    let right_start = asked_on(&shell, &mut cx, 1);
    land_on(&shell, &mut cx, 1, &right_start, home(), 4, 1);
    open_folder(&shell, &mut cx, 0, "/left", home());
    open_folder(&shell, &mut cx, 1, "/right", home());
    settle(&mut cx);

    let mut left_sent = spy(&shell, 0, &mut cx);
    cx.simulate_keystrokes("f5");
    frame(&mut cx);
    let id = snapshot_id(&left_sent());

    // Tab switches focus to the right pane before the left snapshot reply arrives.
    cx.simulate_keystrokes("tab");
    frame(&mut cx);
    assert_eq!(shell.read_with(&cx, |s, _| s.focus_side), 1);

    snapshot_ok(&shell, 0, id, &mut cx);
    assert!(
        card(&shell, 0, &mut cx).is_none(),
        "left Copy To must not open"
    );
    assert!(
        card(&shell, 1, &mut cx).is_none(),
        "right pane must have no card"
    );
    assert_eq!(shell.read_with(&cx, |s, _| s.focus_side), 1);
    assert!(shell.read_with(&cx, |s, cx| !s.modal_card_holds_keyboard(cx)));
    let closed = left_sent();
    assert!(
        closed_snapshot(&closed, id),
        "dropped snapshot must close itself: {closed:?}"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
