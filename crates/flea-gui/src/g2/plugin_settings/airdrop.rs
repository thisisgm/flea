//! The AirDrop page's window facts (board 0401-airdrop-page): what the window knows, and the two rows the window acts on.
use super::page::PluginsPage;
use super::seam::Effect;
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::airdrop::{Page, RECEIVING};
use flea::ui_logic_plugin_settings::builtin::{AIRDROP, FLUX};
use gpui::Context;

impl PluginsPage {
    // The window's facts with the folder this listing saved, so a new choice shows before the window hears of it.
    pub(super) fn airdrop_page(&self) -> Page {
        self.airdrop.clone()
    }

    // Receiving is the window's radio, not a saved setting: the host turns it on or off.
    pub(super) fn airdrop_receiving(&mut self, value: &str) {
        let Some(choice) = RECEIVING.into_iter().find(|choice| *choice == value) else {
            return;
        };
        self.effect = Effect::AirdropReceiving(choice, self.airdrop_page().folder);
    }

    // Board 0401-airdrop-page sets its facts at the right edge. So do Flux, whose status ends with its folder's path,
    // and a page without marks, whose values share the controls' right rail; plugin-git-page keeps a plugin's source
    // after its label.
    pub(super) fn facts_right(&self) -> bool {
        self.open_plugin().is_some_and(|plugin| {
            [AIRDROP, FLUX].contains(&plugin.manifest.id.as_str()) || !self.gutter()
        })
    }

    pub fn set_airdrop(&mut self, page: Page) -> bool {
        if page == self.airdrop {
            return false;
        }
        self.airdrop = page;
        self.rebuild();
        true
    }

    #[cfg(test)]
    pub fn airdrop_facts(&self) -> &Page {
        &self.airdrop
    }

    pub(super) fn take_effect(&mut self) -> Effect {
        std::mem::replace(&mut self.effect, Effect::None)
    }
}

impl PluginsPane {
    pub fn set_airdrop(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page.set_airdrop(page) {
            cx.notify();
        }
    }
}
