use super::*;

#[gpui::test]
fn noscene_a_side_button_behind_an_open_menu_never_navigates(cx: &mut TestAppContext) {
    use gpui::NavigationDirection::{Back, Forward};
    let (shell, mut cx) = open(cx, "default");
    land(&shell, &mut cx, "/files", home(), 1);
    set_cursor(&shell, &mut cx, 1);
    cx.simulate_keystrokes("enter");
    land(&shell, &mut cx, "/files/beta", vec![row("inner", true)], 2);
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("enter");
    land(
        &shell,
        &mut cx,
        "/files/beta/inner",
        vec![row("deep", true)],
        3,
    );
    side_button(&mut cx, Back);
    land(&shell, &mut cx, "/files/beta", vec![row("inner", true)], 4);
    // Both stacks hold a place now, so each refusal below is the menu's and not an empty history.
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("m");
    super::super::menus_tests::answer(&shell, &mut cx, &[0o040755]);
    let open_menu = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.menu_opened())
    };
    assert!(open_menu(&shell, &mut cx), "m opens the row menu");
    side_button(&mut cx, Forward);
    assert_eq!(
        asked(&shell, &mut cx),
        "/files/beta",
        "Forward is refused behind the menu"
    );
    assert!(open_menu(&shell, &mut cx), "and the menu is still open");
    side_button(&mut cx, Back);
    assert_eq!(asked(&shell, &mut cx), "/files/beta", "and so is Back");
    cx.simulate_keystrokes("escape");
    assert!(!open_menu(&shell, &mut cx), "escape closes the menu");
    side_button(&mut cx, Back);
    assert_eq!(
        asked(&shell, &mut cx),
        "/files",
        "with the menu closed Back goes back"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn go_home_leaves_recent_and_filter_input_keeps_tilde(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "default");
    shell.update(&mut cx, |shell, _| shell.strip.home = "/home/test".into());
    land(&shell, &mut cx, "/files", home(), 1);
    cx.simulate_keystrokes("/");
    capital(&mut cx, "~");
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().expect("listing pane");
        assert_eq!(host.filter.owner.query(), "~");
    });
    assert_eq!(asked(&shell, &mut cx), "/files");
    cx.simulate_keystrokes("escape");
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().expect("listing pane");
        host.recent.on = true;
        host.recent.from = "/files".into();
    });
    capital(&mut cx, "~");
    assert_eq!(asked(&shell, &mut cx), "/home/test");
    shell.read_with(&cx, |shell, _| {
        assert!(!shell.panes[0].as_ref().expect("listing pane").recent.on);
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
