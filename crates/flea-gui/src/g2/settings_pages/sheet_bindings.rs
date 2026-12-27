//! Shortcut filters and the live user entries that amend the preset's printed rows.
use super::Sheet;
use flea::keys::user::write::Seen;
use flea::keys::{self, user};
use flea::ui_logic_settings_pages::sheet_keyboard::{spell, Bound};
use flea::ui_logic_settings_pages::{pages::UserKeyFacts, sheet::Candidate, Text};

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
    pub custom_count: usize,
    pub layer: u8,
    pub over: Option<usize>,
    pub inspect: Option<usize>,
    /// Counts each change of preset, language, keyboard or user keys: an offer made under an older count is stale.
    pub epoch: u32,
    #[cfg(test)]
    pub sample_keys: Option<crate::window::user_keys::test_fixture::Sampler>,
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
        if let Some(path) = user::goto_path(action) {
            return path.into();
        }
        let plugins = &self.bindings.facts.plugins;
        if let Some((_, label, _)) = plugins.iter().find(|(id, ..)| id == action) {
            return label.clone();
        }
        user::builtin_label(action).map_or_else(|| action.into(), |key| self.catalog.tr(key))
    }

    // A user entry's chord in the rest list's spelling, on the active group's keycaps.
    fn entry_keys(&self, entry: &user::UserBinding) -> String {
        crate::g2::context_menus::keycaps::chord(&entry.sheet_keys(), self.keycaps.as_ref(), false)
    }

    /// Takes a preset key off the row of the action a user entry took it from (`replaces`). Chords are compared as
    /// the lists spell them, and by the cap and modifier set they name on the live keyboard, so `ctrl-comma` and
    /// `Ctrl+,`, `T` and `Shift+T`, `?` and `Shift+/` are each one key on every layout, while `g` and `G` stay two.
    pub(super) fn strip_taken(&self, all: &mut [Candidate]) {
        let facts = &self.bindings.facts;
        let active = self.editable() || (self.is_palette() && !self.bindings.read_only);
        let (true, Some(verdicts)) = (active, facts.current_verdicts(&self.preset)) else {
            return;
        };
        let board = self.keyboard.as_ref().filter(|_| self.editable());
        let words = board.map(|board| board.cap_words());
        for (entry, verdict) in facts.keys.bindings.iter().zip(verdicts) {
            if let Some(from) = verdict.owner() {
                let Some(row) = all.iter_mut().find(|row| {
                    row.action == from || (row.action.is_empty() && row.menu_action == from)
                }) else {
                    continue;
                };
                let taken = spell(&self.entry_keys(entry));
                let cells = board
                    .zip(words.as_deref())
                    .map(|(board, words)| board.cells(words, &taken));
                let kept = |part: &&str| {
                    let part = spell(part);
                    let shared = board
                        .zip(words.as_deref())
                        .zip(cells.as_deref())
                        .is_some_and(|((board, words), cells)| {
                            board
                                .cells(words, &part)
                                .iter()
                                .any(|cell| cells.contains(cell))
                        });
                    part != taken && !shared
                };
                let parts: Vec<&str> = row.keys.split(" / ").filter(kept).collect();
                row.keys = parts.join(" / ");
            }
        }
    }

    /// Whether the user's keys.toml gives `action` the key a list draws as `key`.
    pub(in crate::g2::settings_pages) fn custom_chord(&self, action: &str, key: &str) -> bool {
        let facts = &self.bindings.facts;
        let key = key.trim_matches(['\u{2066}', '\u{2069}']);
        // On the keyboard the dispatcher's own answer decides, by the cap the key names: a symbol typed with Shift
        // and the key under it are one binding, on any layout.
        if let Some(board) = &self.keyboard {
            let cells = board.cells(&board.cap_words(), key);
            let own = |b: &&Bound| b.user && keys::action_group(&b.action) == action;
            if board
                .bound
                .iter()
                .filter(own)
                .any(|b| cells.contains(&(b.cap, b.mask)))
            {
                return true;
            }
        }
        // A key the keyboard does not draw, F13 for one, is matched by its spelling.
        let Some(verdicts) = facts.current_verdicts(&self.preset) else {
            return false;
        };
        let entries = facts.keys.bindings.iter().zip(verdicts);
        entries
            .filter(|(entry, verdict)| verdict.answers() && entry.row_id() == action)
            .any(|(entry, _)| spell(&self.entry_keys(entry)) == key)
    }

    /// The user's live entries the keyboard could not list: a key it does not draw (F13 through F24, for one) still
    /// has a row to search, to find under Custom and to reset, whatever it runs.
    pub(super) fn append_custom(&self, all: &mut Vec<Candidate>) {
        let facts = &self.bindings.facts;
        let active = self.editable() || (self.is_palette() && !self.bindings.read_only);
        let (true, Some(verdicts)) = (active, facts.current_verdicts(&self.preset)) else {
            return;
        };
        for (entry, verdict) in facts.keys.bindings.iter().zip(verdicts) {
            if !verdict.answers() {
                continue;
            }
            let id = entry.row_id();
            let chord = self.entry_keys(entry);
            let drawn = spell(&chord);
            let Some(row) = all
                .iter_mut()
                .find(|row| row.action == id || (row.action.is_empty() && row.menu_action == id))
            else {
                if self.is_palette() && !self.palette_allows_action(&id) {
                    continue;
                }
                let mut row = Candidate {
                    label: Text::data(self.name_for(&id)),
                    keys: chord,
                    action: id.into_owned(),
                    ..Default::default()
                };
                if self.is_palette()
                    && let Some(reason) = self.eligibility.unavailable_reason(&row.action)
                {
                    row.disabled = true;
                    row.reason = Text::Key(reason);
                }
                all.push(row);
                continue;
            };
            if !row.keys.split(" / ").any(|alt| spell(alt) == drawn) {
                if !row.keys.is_empty() {
                    row.keys.push_str(" / ");
                }
                row.keys.push_str(&chord);
            }
        }
    }

    /// Built-in listing actions with no chord in this preset and unbound commands from keys.toml stay searchable and bindable.
    pub(super) fn append_unbound(&self, all: &mut Vec<Candidate>) {
        if !self.editable() {
            return;
        }
        for group in keys::SHEET_GROUPS {
            for &action in group.actions {
                if all.iter().any(|row| row.action == action) || !self.can_bind(action) {
                    continue;
                }
                all.push(Candidate {
                    label: Text::data(self.name_for(action)),
                    action: action.to_owned(),
                    ..Default::default()
                });
            }
        }
        for row in keys::UNBOUND_ACTIONS {
            if all.iter().any(|existing| existing.action == row.action) {
                continue;
            }
            all.push(Candidate {
                label: Text::Key(row.label_key),
                keys: String::new(),
                action: row.action.to_owned(),
                ..Default::default()
            });
        }
    }

    pub(in crate::g2::settings_pages) fn custom_entries<'a>(
        &'a self,
        action: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        let facts = &self.bindings.facts;
        facts
            .keys
            .row_entries(action, facts.current_verdicts(&self.preset))
    }

    pub(super) fn filter_bindings(&mut self, all: &mut Vec<Candidate>) {
        let Some(board) = &self.keyboard else { return };
        let bindings = &self.bindings;
        let mut count = 0;
        all.retain(|row| {
            let custom = self.custom_entries(&row.action).next().is_some();
            count += usize::from(custom);
            let matches = match bindings.filter {
                Filter::All => true,
                Filter::Custom => custom,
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
        self.bindings.custom_count = count;
    }
}
