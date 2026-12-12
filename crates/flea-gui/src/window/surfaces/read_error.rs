//! A failed scan retains its requested path separately from the last good breadcrumb.
use super::{Facts, Shell};
use crate::path::crumbs::{alias_at, crumbs, fit_crumbs};
use flea::{keys::presentation::key_of, ui_logic_status_feedback::errors::sentence};

impl Shell {
    pub(super) fn read_error(&self, side: usize, target: &str) -> Option<Facts> {
        let catalog = &self.locale.catalog;
        let surface = &self.surfaces[side];
        let refusal = surface.refusal.as_ref()?;
        let mut facts = surface.refused(catalog)?;
        if surface.said.is_some() || refusal.operation != "scan" {
            return Some(facts);
        }
        let alias = alias_at(target, &self.chrome.aliases);
        let home = std::env::var("HOME").unwrap_or_default();
        let parts = crumbs(target, &home, alias.as_ref());
        let mut path: String = fit_crumbs(parts, 64)
            .into_iter()
            .map(|part| part.text)
            .collect();
        path.retain(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'));
        let error = sentence("scan", &refusal.message, &path);
        if error.key != "feedback.error.unread_named" {
            return Some(facts);
        }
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
