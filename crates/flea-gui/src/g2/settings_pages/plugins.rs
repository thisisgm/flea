use super::view::SettingsView;
use crate::g2::plugin_settings::page::Card;
use gpui::{Context, KeyDownEvent, Window};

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
