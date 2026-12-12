//! A failed scan retains its requested path separately from the last good breadcrumb.
use super::{Facts, Kind, Shell, Surfaces};
use crate::path::crumbs::{alias_at, crumbs, fit_crumbs};
use flea::{keys::presentation::key_of, ui_logic_status_feedback::errors::sentence};

impl Surfaces {
    pub(in crate::window) fn displayed_scan_error(&self) -> Option<u64> {
        self.shown.filter(|(kind, _, _)| *kind == Kind::Error)?;
        self.scan_error
    }
}

impl Shell {
    // Keep the queue entry for announcements and Escape. Only its own mounted pane can replace its paint.
    pub(in crate::window) fn report_scan_error(
        &mut self,
        side: usize,
        message: &str,
        named: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        let text = sentence("scan", message, named).render(&self.locale.catalog);
        self.surfaces[side].scan_error =
            self.status_messages(cx, |messages, now| messages.say_tracked_error(&text, now));
    }

    pub(super) fn read_error(&self, side: usize, target: &str) -> Option<Facts> {
        let catalog = &self.locale.catalog;
        let surface = &self.surfaces[side];
        let refusal = surface.refusal.as_ref()?;
        if surface.said.is_some() || refusal.operation != "scan" {
            return None;
        }
        let alias = alias_at(target, &self.chrome.aliases);
        let home = std::env::var("HOME").unwrap_or_default();
        let parts = crumbs(target, &home, alias.as_ref());
        const ERROR_PATH_BUDGET: usize = 64;
        let mut path: String = fit_crumbs(parts, ERROR_PATH_BUDGET)
            .into_iter()
            .map(|part| part.text)
            .collect();
        path.retain(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'));
        let error = sentence("scan", &refusal.message, &path);
        if error.key != "feedback.error.unread_named" {
            return None;
        }
        let mut facts = surface.refused(catalog)?;
        facts.sentence = error.render(catalog).into();
        let action = catalog.tr("keys.action.pathBar");
        let key = catalog.keycap(&key_of(self.key_preset(), "pathBar", "ctrl"));
        facts.detail = if key.is_empty() {
            action
        } else {
            format!("{action} · {key}")
        }
        .into();
        Some(facts)
    }
}
