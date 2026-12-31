//! The Plugins section as Settings search reads it, and the page a search hit opens.
use super::page::{Card, PluginsPage};
use super::view::PluginsPane;
use crate::g2::settings_pages::input::Host;
use flea::ui_logic_plugin_settings::{
    builtin::FLUX,
    flux,
    pages::{self, Row, Update},
};
use flea::ui_logic_settings_pages::{
    rows::{Kind, Row as Found},
    Text,
};
use gpui::Context;

impl PluginsPage {
    /// Each installed plugin as a heading under its name, over its page's labelled controls; ids read plugin/row.
    pub fn search_rows(&self) -> Vec<Found> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            let id = &plugin.manifest.id;
            out.push(Found {
                kind: Kind::Group,
                id: format!("{id}/"),
                label: Text::data(pages::name(plugin, &self.i18n)),
                ..Found::default()
            });
            for row in pages::page_rows_with_facts(
                plugin,
                &Update::Idle,
                Some(&self.airdrop),
                &self.flux,
                &self.i18n,
            ) {
                let label = match &row {
                    Row::Check { label, .. }
                    | Row::Choice { label, .. }
                    | Row::Number { label, .. }
                    | Row::Field { label, .. }
                    | Row::Favourite { label, .. } => label,
                    Row::Action { id, label, .. }
                        if matches!(id.as_str(), flux::FOLDER_ID | flux::DISCOVER_ID) =>
                    {
                        label
                    }
                    // The master switch repeats the plugin's own name, so only the other headings count.
                    Row::Group {
                        label,
                        switch: None,
                        ..
                    } if !row.id().is_empty() => label,
                    _ => continue,
                };
                out.push(Found {
                    kind: Kind::Action,
                    id: format!("{id}/{}", row.id()),
                    label: Text::data(label.clone()),
                    ..Found::default()
                });
            }
        }
        out
    }

    /// A search hit puts the cursor on its row. Flux targets keep it while their live actions are unavailable.
    pub fn reveal(&mut self, plugin: &str, row: &str) {
        if !self.plugins.iter().any(|p| p.manifest.id == plugin) {
            return;
        }
        self.card = Card::None;
        self.open = Some(plugin.to_string());
        self.cursor = None;
        self.focus = row.to_string();
        self.rebuild();
    }
}

impl PluginsPane {
    pub fn open_at(&mut self, plugin: &str, row: &str, cx: &mut Context<Self>) {
        self.follow_cursor = true;
        self.page.reveal(plugin, row);
        self.sync_editor();
        if plugin == FLUX {
            cx.emit(super::seam::Effect::Flux(flux::Command::Refresh));
        }
        cx.notify();
    }
}
