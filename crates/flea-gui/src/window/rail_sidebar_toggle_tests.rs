//! The toolbar restores a hidden rail through native pointer and keyboard input.
use super::*;
use crate::path::chrome::SIDEBAR;

fn change(shell: &Entity<Shell>, patch: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.change_settings(jsondoc::parse(patch).unwrap(), window, cx);
    });
    frame(cx);
}

fn button(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    ipc(shell, "chromeButtonCentre", &["sidebar"], cx)
        .stdout
        .trim()
        .to_owned()
}

fn click_sidebar(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let centre = button(shell, cx);
    let (x, y) = centre.split_once(' ').expect("drawn sidebar button");
    let at = point(px(x.parse().unwrap()), px(y.parse().unwrap()));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
}

fn key(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frame(cx);
}

fn assert_rail(
    shell: &Entity<Shell>,
    mode: Mode,
    shown: bool,
    pinned: bool,
    cx: &mut VisualTestContext,
) {
    shell.read_with(cx, |shell, cx| {
        let rail = &shell.rail.as_ref().unwrap().host.read(cx).rail;
        assert_eq!(rail.mode(), mode);
        assert_eq!(rail.shown(), shown);
        assert_eq!(shell.launch.settings.rail_pinned, pinned);
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        assert_eq!(chrome.inputs.sidebar, (!shown).then_some(false));
        assert_eq!(chrome.frame.borrow().controls[SIDEBAR].reachable, !shown);
    });
    assert_eq!(button(shell, cx).is_empty(), shown);
}

#[gpui::test]
fn ctrl_b_hides_a_docked_rail_and_the_toolbar_restores_it(cx: &mut TestAppContext) {
    let (shell, cx) = open(false, cx);
    frame(cx);
    let back = ipc(&shell, "chromeButtonCentre", &["arrow-left"], cx).stdout;
    assert_rail(&shell, Mode::Docked, true, false, cx);

    key(cx, "ctrl-b");
    assert_rail(&shell, Mode::Hidden, false, false, cx);
    click_sidebar(&shell, cx);
    assert_rail(&shell, Mode::Docked, true, false, cx);
    assert_eq!(
        ipc(&shell, "chromeButtonCentre", &["arrow-left"], cx).stdout,
        back
    );
}

#[gpui::test]
fn auto_hide_button_disappears_while_pinned_or_hover_revealed(cx: &mut TestAppContext) {
    let (shell, cx) = open(true, cx);
    change(
        &shell,
        r#"{"places":{"autoHide":true,"sidebarWidth":256}}"#,
        cx,
    );
    assert_rail(&shell, Mode::Overlay, false, false, cx);

    click_sidebar(&shell, cx);
    assert_rail(&shell, Mode::Docked, true, true, cx);
    let state = jsondoc::parse(&ipc(&shell, "railState", &[], cx).stdout).unwrap();
    assert_eq!(
        state.get("inset").and_then(jsondoc::Json::as_f64),
        Some(256.)
    );
    change(&shell, r#"{"hidden":true}"#, cx);
    assert_rail(&shell, Mode::Docked, true, true, cx);

    key(cx, "ctrl-b");
    assert_rail(&shell, Mode::Overlay, false, false, cx);
    cx.simulate_mouse_move(point(px(5.), px(100.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(crate::rail::DWELL_MS));
    frame(cx);
    assert_rail(&shell, Mode::Overlay, true, false, cx);
    cx.simulate_mouse_move(point(px(500.), px(100.)), None, Modifiers::none());
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(crate::rail::SETTLE_MS));
    frame(cx);
    assert_rail(&shell, Mode::Overlay, false, false, cx);

    click_sidebar(&shell, cx);
    change(&shell, r#"{"places":{"autoHide":false}}"#, cx);
    assert_rail(&shell, Mode::Hidden, false, false, cx);
    change(&shell, r#"{"places":{"autoHide":true}}"#, cx);
    assert_rail(&shell, Mode::Overlay, false, false, cx);
}

#[gpui::test]
fn narrow_auto_hide_click_and_ctrl_b_reveal_a_drawn_overlay(cx: &mut TestAppContext) {
    let (shell, cx) = open(false, cx);
    cx.simulate_resize(gpui::size(px(350.), px(600.)));
    change(
        &shell,
        r#"{"places":{"autoHide":true,"sidebarWidth":256}}"#,
        cx,
    );
    assert_rail(&shell, Mode::Overlay, false, false, cx);
    let places = shell.read_with(cx, |shell, _| {
        shell.launch.settings.data.get("places").cloned()
    });

    for pointer in [true, false] {
        if pointer {
            click_sidebar(&shell, cx);
        } else {
            key(cx, "ctrl-b");
        }
        cx.executor().advance_clock(Duration::from_millis(
            crate::rail::SETTLE_MS + crate::rail::OPEN_MS,
        ));
        frame(cx);
        assert_rail(&shell, Mode::Overlay, true, false, cx);
        shell.read_with(cx, |shell, cx| {
            let host = shell.rail.as_ref().unwrap().host.read(cx);
            assert!(host.cover().is_some(), "the overlay actually draws");
            assert_eq!(shell.launch.settings.data.get("places"), places.as_ref());
        });
        assert_eq!(ipc(&shell, "focusView", &[], cx).stdout.trim(), "rail");
        key(cx, "ctrl-b");
        assert_rail(&shell, Mode::Overlay, false, false, cx);
        assert_eq!(ipc(&shell, "focusView", &[], cx).stdout.trim(), "list");
    }

    cx.simulate_resize(gpui::size(px(1000.), px(600.)));
    frame(cx);
    assert_rail(&shell, Mode::Overlay, false, false, cx);
    click_sidebar(&shell, cx);
    assert_rail(&shell, Mode::Docked, true, true, cx);
    cx.simulate_resize(gpui::size(px(350.), px(600.)));
    frame(cx);
    assert_rail(&shell, Mode::Overlay, false, false, cx);
}

#[gpui::test]
fn hidden_sidebar_is_first_in_chrome_and_activation_returns_to_the_right_pane(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(false, cx);
    cx.simulate_resize(gpui::size(px(1000.), px(600.)));
    shell.update(cx, |shell, _| {
        shell.view = crate::window::startup::View::Dual;
        shell.panes[1] = Some(crate::window::pane::PaneHost::new(
            "/right".into(),
            None,
            620.,
            &shell.locale,
        ));
    });
    change(&shell, r#"{"places":{"rail":"hidden"}}"#, cx);
    assert_rail(&shell, Mode::Hidden, false, false, cx);
    key(cx, "tab");
    shell.read_with(cx, |shell, _| assert_eq!(shell.focus_side, 1));
    key(cx, "tab");
    shell.read_with(cx, |shell, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        assert!(chrome.frame.borrow().controls[SIDEBAR].focused);
    });

    key(cx, "enter");
    assert_rail(&shell, Mode::Docked, true, false, cx);
    assert_eq!(ipc(&shell, "focusView", &[], cx).stdout.trim(), "list");
    shell.read_with(cx, |shell, _| assert_eq!(shell.focus_side, 1));
}
