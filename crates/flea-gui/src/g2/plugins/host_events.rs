use super::Host;
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::{builtin::TAILSCALE, manifest::Invalid};
use gpui::Context;

impl Host {
    pub(crate) fn revision(&self, plugin: &str) -> u64 {
        self.revisions.get(plugin).copied().unwrap_or(0)
    }

    pub(super) fn bump_revision(&mut self, plugin: &str) {
        self.revision_seq = self.revision_seq.saturating_add(1);
        self.revisions.insert(plugin.to_owned(), self.revision_seq);
    }

    pub(super) fn handle_plugin_op(&mut self, doc: &Json, cx: &mut Context<Self>) {
        let ok = doc.get("ok").and_then(Json::as_bool) == Some(true);
        let op = doc.get("op").and_then(Json::as_str).unwrap_or("");
        let plugin = doc.get("plugin").and_then(Json::as_str).unwrap_or("");
        // A switch-off, or a change that was refused, leaves nothing new to ask.
        if ok && plugin == TAILSCALE && op != "disable" {
            self.wake_tailnet();
        }
        if ok && !plugin.is_empty() && matches!(op, "update" | "add" | "enable") {
            self.bump_revision(plugin);
            if op == "update" {
                self.answers.retain(|(id, _), _| id != plugin);
                self.last_file_icons.remove(plugin);
            }
        }
        self.refresh();
        cx.notify();
    }

    pub(super) fn handle_plugin_event(&mut self, doc: &Json, cx: &mut Context<Self>) -> bool {
        if doc.get("t").and_then(Json::as_str) != Some("pluginevent") {
            return false;
        }
        if let Some(plugin) = doc.get("plugin").and_then(Json::as_str) {
            let op = doc
                .get("message")
                .and_then(|m| m.get("op"))
                .and_then(Json::as_str);
            if op == Some("stopped") {
                let detail = doc
                    .get("message")
                    .and_then(|m| m.get("error"))
                    .and_then(Json::as_str)
                    .unwrap_or("plugin exited")
                    .to_owned();
                self.ready.remove(plugin);
                self.answers.retain(|(id, _), _| id != plugin);
                self.last_file_icons.remove(plugin);
                if let Some(entry) = self.plugins.iter_mut().find(|p| p.manifest.id == plugin) {
                    entry.failure = Some(Invalid::new("start", detail));
                }
                self.refresh();
                cx.notify();
            } else if op == Some("reloaded") {
                self.bump_revision(plugin);
                cx.notify();
            }
        }
        super::super::emblems::receive_event(doc, cx);
        true
    }
}
