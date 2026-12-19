//! Shortcut filters and the live user entries that amend the preset's printed rows.
use super::Sheet;
use flea::keys::user::write::Seen;
use flea::keys::{
    self,
    user::{self, Verdict},
};
use flea::ui_logic_settings_pages::{pages::UserKeyFacts, sheet::Candidate};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Custom,
    Unbound,
}

#[derive(Default)]
pub struct Bindings {
    pub width: Option<(crate::list::Typeface, f32)>,
    pub seen: Option<Seen>,
    pub facts: UserKeyFacts,
    pub read_only: bool,
    pub filter: Filter,
    pub layer: u8,
    pub over: Option<usize>,
    pub inspect: Option<usize>,
}

impl Sheet {
    pub fn editable(&self) -> bool {
        self.keyboard.is_some() && !self.bindings.read_only
    }

    pub fn can_bind(&self, action: &str) -> bool {
        static IDS: std::sync::LazyLock<Vec<&str>> =
            std::sync::LazyLock::new(keys::actions::builtin_ids);
        self.editable()
            && (IDS.binary_search(&action).is_ok() || self.bindings.facts.declares(action))
    }

    pub fn layer(&self) -> u8 {
        self.held | self.bindings.layer
    }

    pub fn toggle_layer(&mut self, bit: u8) {
        self.bindings.layer = if bit == 0 {
            0
        } else {
            self.bindings.layer ^ bit
        };
        self.bindings.inspect = None;
        self.forget();
        self.requery();
    }

    pub fn inspect(&mut self, cap: usize) {
        let old = self.bindings.inspect;
        self.bindings.inspect = (old != Some(cap)).then_some(cap);
        self.bindings.filter = Filter::All;
        self.forget();
        self.requery();
    }

    // Rebind only an unambiguous live shortcut. Multiple hand-written alternatives stay independent.
    pub fn rebind_index(&self, action: &str) -> Option<usize> {
        let facts = &self.bindings.facts;
        let verdicts = facts.current_verdicts(&self.preset)?;
        let mut live =
            facts
                .keys
                .bindings
                .iter()
                .zip(verdicts)
                .enumerate()
                .filter(|(_, (entry, verdict))| {
                    entry.action == action && verdict.answers() && entry.preset == "all"
                });
        let (index, _) = live.next()?;
        live.next().is_none().then_some(index)
    }

    pub fn name_for(&self, action: &str) -> String {
        if let Some(row) = self.rows.iter().find(|row| row.action == action) {
            return row.label.clone();
        }
        if let Some(bound) = self
            .keyboard
            .as_ref()
            .and_then(|board| board.bound.iter().find(|b| b.action == action))
        {
            return bound.label.clone();
        }
        user::builtin_label(action).map_or_else(|| action.into(), |key| self.catalog.tr(key))
    }

    pub(super) fn adjust_defaults(&self, all: &mut [Candidate]) {
        if !self.editable() {
            return;
        }
        let facts = &self.bindings.facts;
        let Some(verdicts) = facts.current_verdicts(&self.preset) else {
            return;
        };
        for (entry, verdict) in facts.keys.bindings.iter().zip(verdicts) {
            if let Verdict::Replaces(from) | Verdict::Removed(from) = verdict {
                let Some(row) = all.iter_mut().find(|row| row.action == *from) else {
                    continue;
                };
                let taken = entry.sheet_keys();
                row.keys = row
                    .keys
                    .split(" / ")
                    .filter(|key| !key.eq_ignore_ascii_case(&taken))
                    .collect::<Vec<_>>()
                    .join(" / ");
            }
        }
    }

    pub(in crate::g2::settings_pages) fn custom_chord(&self, action: &str, key: &str) -> bool {
        let facts = &self.bindings.facts;
        let key = key.trim_matches(['\u{2066}', '\u{2069}']);
        facts
            .current_verdicts(&self.preset)
            .is_some_and(|verdicts| {
                facts
                    .keys
                    .bindings
                    .iter()
                    .zip(verdicts)
                    .any(|(entry, verdict)| {
                        verdict.answers()
                            && entry.action == action
                            && super::lookup::spelled(
                                &entry.sheet_keys(),
                                self.keycaps.as_ref(),
                                false,
                                true,
                            ) == key
                    })
            })
    }

    pub(super) fn append_custom(&self, all: &mut [Candidate]) {
        let facts = &self.bindings.facts;
        // A shortcut outside the drawn block (F13 through F24, for instance) is still searchable.
        if self.editable()
            && let Some(verdicts) = facts.current_verdicts(&self.preset)
        {
            for (entry, verdict) in facts.keys.bindings.iter().zip(verdicts) {
                if !verdict.answers() {
                    continue;
                }
                if let Some(row) = all.iter_mut().find(|row| row.action == entry.action) {
                    let chord = crate::g2::context_menus::keycaps::chord(
                        &entry.sheet_keys(),
                        self.keycaps.as_ref(),
                        false,
                    );
                    if !row
                        .keys
                        .split(" / ")
                        .any(|alt| alt.eq_ignore_ascii_case(&chord))
                    {
                        if !row.keys.is_empty() {
                            row.keys.push_str(" / ");
                        }
                        row.keys.push_str(&chord);
                    }
                }
            }
        }
    }

    pub(super) fn filter_bindings(&self, all: &mut Vec<Candidate>) {
        let Some(board) = &self.keyboard else { return };
        let bindings = &self.bindings;
        let facts = &bindings.facts;
        all.retain(|row| {
            let matches = match bindings.filter {
                Filter::All => true,
                Filter::Custom => facts.keys.touches(&row.action),
                Filter::Unbound => row.keys.is_empty(),
            };
            matches
                && (bindings.inspect.is_none() && bindings.layer == 0
                    || board.bound.iter().any(|b| {
                        b.mask == bindings.layer
                            && bindings.inspect.is_none_or(|cap| cap == b.cap)
                            && keys::action_group(&b.action) == row.action
                    }))
        });
    }
}
