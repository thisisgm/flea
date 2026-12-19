use super::{page::PluginsPage, seam::Effect, view::PluginsPane};
use flea::ui_logic_plugin_settings::{
    builtin::FLUX,
    flux::{Command, Page, DISCOVER_ID, FOLDER_ID, SERVICE_ID},
};
use gpui::Context;

// A temporarily unavailable search target still owns the cursor. Row activation checks availability.
pub(super) fn keeps_focus(row: &str) -> bool {
    matches!(row, SERVICE_ID | FOLDER_ID | DISCOVER_ID)
}

impl PluginsPage {
    pub(super) fn flux_service(&mut self, value: &str) {
        let requested = match value {
            "on" => true,
            "off" => false,
            _ => return,
        };
        let running = self.flux.status.as_ref().is_some_and(|s| s.running());
        if requested != running
            || (!requested
                && self.flux.status.as_ref().is_some_and(|s| {
                    s.code == "statusFailed" || s.code == "timeout" || s.code == "invalid"
                }))
        {
            self.effect = Effect::Flux(if requested { Command::On } else { Command::Off });
        }
    }
}

impl PluginsPane {
    pub fn begin_flux(&mut self, request: Command, cx: &mut Context<Self>) -> bool {
        if self.page.flux.busy
            || !self.page.open_plugin().is_some_and(|plugin| {
                plugin.manifest.id == FLUX
                    && (request == Command::Refresh || (plugin.enabled && plugin.failure.is_none()))
            })
        {
            return false;
        }
        self.page.flux.busy = true;
        self.page.rebuild();
        cx.notify();
        true
    }

    pub fn set_flux(&mut self, result: Page, cx: &mut Context<Self>) {
        self.page.flux = result;
        self.page.rebuild();
        cx.notify();
    }
}

#[cfg(test)]
#[path = "flux_tests.rs"]
mod tests;
