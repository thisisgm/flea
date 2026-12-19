use super::view::SettingsView;
use crate::g2::plugin_settings::page::Card;
use gpui::{Context, KeyDownEvent, MouseDownEvent, Window};

pub(super) fn key(
    view: &mut SettingsView,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> bool {
    if view.panel.query.is_some()
        || view.panel.section != "plugins"
        || view.panel.side != super::Side::Pane
    {
        return false;
    }
    let Some(plugin) = &view.plugins else {
        return false;
    };
    let pane = plugin.read(cx);
    if event.keystroke.key == "tab" && *pane.page().card() == Card::None && !pane.menu_shows() {
        return false;
    }
    plugin.update(cx, |plugin, cx| plugin.on_key(event, window, cx));
    true
}

pub(super) fn pointer_down(
    view: &mut SettingsView,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) {
    if view.panel.query.as_deref() == Some("")
        && let Some(plugin) = &view.plugins
        && plugin.read(cx).menu_row_at(event.position)
    {
        let focus = plugin.read(cx).focus_handle().clone();
        view.panel.close_search();
        view.panel.side = super::Side::Pane;
        view.flush(cx);
        window.focus(&focus, cx);
    } else if view.panel.query.is_none() {
        view.panel.side = super::Side::Pane;
        view.sync_plugin_input(cx);
    }
}
