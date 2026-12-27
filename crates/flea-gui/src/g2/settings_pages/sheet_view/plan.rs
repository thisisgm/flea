//! Proves a planned key edit on the live keyboard before the sheet offers or writes it, and the sheet's own Reset keys.
use super::SheetView;
use crate::window::input::modifiers;
use crate::window::user_keys::layout::Cache;
use flea::keys::user::{
    self,
    write::{self, Change, Seen},
    Refusal,
};
use flea::keys::{CONTROL, SHIFT};
use gpui::{Context, KeyDownEvent, Window};

/// A modifier pressed alone is no chord, whatever the platform calls it: AltGr reads `alt_r` or `iso_level3_shift`.
pub(super) fn modifier_key(key: &str) -> bool {
    let side = key.strip_suffix("_l").or_else(|| key.strip_suffix("_r"));
    matches!(
        side.unwrap_or(key),
        "control"
            | "shift"
            | "alt"
            | "platform"
            | "function"
            | "super"
            | "meta"
            | "altgr"
            | "iso_level3_shift"
            | "iso_level5_shift"
    )
}

impl SheetView {
    /// Whether `change` holds: the file it would leave is read back and resolved against the keyboard as a key press
    /// will be, in this window's reading direction. Every entry it adds or amends must answer its chord, and no entry
    /// that answered before may stop; a refusal is the writer's own, for a change it could not apply.
    pub(super) fn holds(
        &self,
        seen: &Seen,
        change: &Change,
        window: &Window,
        cx: &Context<Self>,
    ) -> Result<bool, Refusal> {
        let bindings = &self.sheet.bindings;
        let keys = &bindings.facts.keys;
        let before = match seen {
            Seen::Absent => "",
            Seen::Text(text) => text.as_str(),
        };
        let planned = user::parse(&write::apply(before, change)?);
        let entries = keys.bindings.iter().chain(&planned.bindings);
        let masks = entries.flat_map(|binding| binding.required_modifiers());
        let mapper = cx.keyboard_mapper().clone();
        let layout = (cx.keyboard_layout().id(), window.layout_mirrored());
        let mut cache = Cache::default();
        cache.refresh(layout, masks, |held, caps| {
            #[cfg(test)]
            if let Some(samples) = bindings.sample_keys {
                return samples(held, caps);
            }
            mapper.shortcut_samples(held, caps)
        });
        let declares = |id: &str| bindings.facts.declares(id);
        let preset = &self.sheet.preset;
        let was = keys.verdicts(preset, &declares, &cache.projection);
        let now = planned.verdicts(preset, &declares, &cache.projection);
        let caps_conflict = planned
            .bindings
            .iter()
            .rev()
            .take(change.add.len())
            .any(|binding| cache.projection.has_caps_conflict(preset, binding));
        Ok(!caps_conflict && keys.holds(change, &was, &now))
    }

    /// The search's Reset keys, for a keyboard with no pointer: Ctrl+R puts the chosen row back to its default, and
    /// Ctrl+Shift+R asks to reset them all, as the two buttons do. True when the key was one of them and had work.
    pub(crate) fn reset_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let press = &event.keystroke;
        let held = modifiers(window.modifiers()) | modifiers(press.modifiers);
        if press.key != "r" || !self.searching() || !self.sheet.editable() || self.editing() {
            return false;
        }
        let keys = &self.sheet.bindings.facts.keys;
        let chosen = || {
            let row = self.sheet.ranked.get(self.sheet.cursor)?;
            (self.sheet.chosen() && self.sheet.custom_entries(&row.action).next().is_some())
                .then(|| row.action.clone())
        };
        let target = match held {
            CONTROL => chosen().map(Some),
            all if all == CONTROL | SHIFT => (!keys.bindings.is_empty()).then_some(None),
            _ => None,
        };
        let Some(target) = target else {
            return false;
        };
        // A held key resets once; its repeats stay with it and do not go on to look the chord up.
        if !event.is_held {
            self.reset(target.as_deref(), cx);
        }
        true
    }
}
