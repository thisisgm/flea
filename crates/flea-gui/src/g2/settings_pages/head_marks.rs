//! What leads the Settings head: the pane's own mark, and on a plugin's page the way back to the installed list.
use super::{
    marks::{inherited_mark, mark},
    seams::Ink,
    view::SettingsView,
};
use crate::locale_geometry::Direction;
use flea::ui_logic_settings_pages::pages::{section_index, SECTIONS};
use gpui::{div, prelude::*, AnyElement, Context, Pixels};

impl SettingsView {
    pub(super) fn head_marks(
        &self,
        ink: &Ink,
        button: Pixels,
        glyph: f32,
        dimmed: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // A search looks through every section, so its pane keeps the mark Settings itself wears.
        let page = self
            .plugins
            .as_ref()
            .filter(|_| self.panel.section == "plugins" && !self.panel.searching())
            .and_then(|plugins| plugins.read(cx).head_mark(glyph, ink.foreground));
        let slot = |name: &'static str, mark: AnyElement| {
            div()
                .debug_selector(move || format!("settings-head-{name}"))
                .flex_none()
                .child(mark)
                .into_any_element()
        };
        let Some(page) = page else {
            // A search looks through every section, so its pane keeps the mark Settings itself wears.
            let name = if self.panel.searching() {
                "sliders"
            } else {
                SECTIONS[section_index(self.panel.section)].glyph
            };
            return vec![slot(
                name,
                mark(name, glyph, ink.foreground).into_any_element(),
            )];
        };
        let colors = ink.controls;
        let chevron = if Direction::from_locale(self.panel.catalog.locale()).is_rtl() {
            "chevron-right"
        } else {
            "chevron-left"
        };
        let back = self
            .probe
            .attach(div(), "head-back")
            .debug_selector(|| "settings-back".into())
            .id("settings-back")
            .role(gpui::Role::Button)
            .aria_label(self.panel.catalog.tr("plugins.back.label"))
            .size(button)
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        let back = crate::controls::button_plate(
            back,
            self.panel.facts.corner,
            colors.control_ink,
            (colors.hover_fill, colors.hover_ink),
        );
        let back = back
            .when(!dimmed, |back| {
                crate::controls::tooltip(back, self.panel.catalog.tr("plugins.back.label"))
            })
            .child(inherited_mark(chevron, glyph))
            .on_click(cx.listener(|view, _, window, cx| {
                if view.editor.retired {
                    return;
                }
                if let Some(plugins) = view.plugins.clone() {
                    view.panel.side = super::Side::Pane;
                    plugins.update(cx, |plugins, cx| plugins.back(window, cx));
                    cx.notify();
                }
            }));
        vec![
            back.into_any_element(),
            slot("plugin", page.into_any_element()),
        ]
    }
}
