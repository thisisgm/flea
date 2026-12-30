//! Dropdown focus handoff in the mounted Settings window.
use super::{
    plugin_layout::{open_on, walk_to, Wire},
    SettingsView,
};
use crate::g2::plugin_settings::view::PluginsPane;
use gpui::{Entity, TestAppContext};
use std::rc::Rc;

fn icons_choice(
    cx: &mut TestAppContext,
) -> (
    Entity<SettingsView>,
    Entity<PluginsPane>,
    gpui::VisualTestContext,
) {
    use crate::g2::plugin_settings::choice_tests::{draw, plugin_from, EXAMPLE, PRESET};

    let (settings, plugins, mut cx) = open_on(cx, Rc::new(Wire), vec![plugin_from(EXAMPLE, None)]);
    walk_to(&mut cx, &plugins, "example.file-icons");
    cx.simulate_keystrokes("enter");
    walk_to(&mut cx, &plugins, PRESET);
    draw(&mut cx);
    (settings, plugins, cx)
}

#[gpui::test]
fn plugins_choice_menu_keeps_slash_down_and_escape_in_settings(cx: &mut TestAppContext) {
    use crate::g2::plugin_settings::choice_tests::draw;

    let (settings, plugins, mut cx) = icons_choice(cx);
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    cx.simulate_keystrokes("/ down");
    draw(&mut cx);
    cx.update(|_, cx| {
        assert!(settings.read(cx).panel.query.is_none());
        assert_eq!(plugins.read(cx).menu_state().unwrap().1, Some(1));
    });
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    cx.update(|_, cx| {
        assert!(!plugins.read(cx).menu_shows());
        let settings = settings.read(cx);
        assert!(settings.panel.query.is_none());
        assert!(!settings.editor.retired);
    });
}

#[gpui::test]
fn plugins_choice_click_takes_focus_from_empty_settings_search(cx: &mut TestAppContext) {
    use crate::g2::plugin_settings::choice_tests::{draw, drawn, index_of, PRESET};

    let (settings, plugins, mut cx) = icons_choice(cx);
    cx.simulate_keystrokes("/");
    draw(&mut cx);
    cx.update(|window, cx| {
        assert_eq!(settings.read(cx).panel.query.as_deref(), Some(""));
        assert!(settings.read(cx).focus.is_focused(window));
    });
    let index = index_of(&plugins, &mut cx, PRESET);
    let trigger = drawn(&plugins, &mut cx, &format!("trigger:{index}")).unwrap();
    cx.simulate_click(trigger.center(), gpui::Modifiers::none());
    draw(&mut cx);
    cx.update(|window, cx| {
        assert!(settings.read(cx).panel.query.is_none());
        assert!(plugins.read(cx).focus_handle().is_focused(window));
        assert_eq!(plugins.read(cx).menu_state().unwrap().1, Some(0));
    });
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    assert_eq!(
        plugins.read_with(&cx, |pane, _| pane.menu_state().unwrap().1),
        Some(1)
    );
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    cx.update(|_, cx| {
        assert!(!plugins.read(cx).menu_shows());
        assert!(!settings.read(cx).editor.retired);
    });
}
