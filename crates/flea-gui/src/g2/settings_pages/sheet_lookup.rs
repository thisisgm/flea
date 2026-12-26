//! The sheet's drawn keyboard state: held modifiers, looked-up chords, and the even column split beside a keyboard.
use super::super::sheet_view::{palette_heading_height, result_heading};
use super::Sheet;
use crate::g2::context_menus::keycaps;
use crate::locale_geometry::isolate_ltr;
use flea::keys::display::KeycapSnapshot;
use flea::keys::{action_group, presentation, SheetGroup, SHEET_GROUPS, SHIFT};
use flea::ui_logic_settings_pages::sheet::Candidate;
use flea::ui_logic_settings_pages::sheet_keyboard::{
    canonical, group_of, held_words, spell, SheetKeyboard,
};
use flea::ui_logic_settings_pages::Text;
use std::borrow::Cow;

/// A list row under the pointer, whose keys the keyboard lights: a rest row's action, or a held row's binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hover {
    Action(String),
    Result(usize),
    Binding { mask: u8, cap: usize },
}

pub(super) type Grouped<'a> = (usize, &'static SheetGroup, Vec<&'a presentation::SheetRow>);

/// Moves the column break to the group boundary where the two columns' rows differ least.
pub(super) fn balance(groups: &mut [Grouped]) {
    let total: usize = groups.iter().map(|(_, _, rows)| rows.len()).sum();
    let mut left = 0;
    let mut best = (usize::MAX, groups.len());
    for index in 1..groups.len() {
        left += groups[index - 1].2.len();
        let gap = left.abs_diff(total - left);
        if gap < best.0 {
            best = (gap, index);
        }
    }
    for (index, group) in groups.iter_mut().enumerate() {
        group.0 = usize::from(index >= best.1);
    }
}

impl Sheet {
    /// The modifiers now held; releasing any of them ends a looked-up chord, which named the set it was pressed with.
    pub fn hold(&mut self, held: u8) {
        let released = self.held & !held != 0;
        // Another held set redraws the list under the pointer, so the hovered row is gone.
        if held != self.held {
            self.hover = None;
            // Another held list starts at its top; a search keeps its place as Shift types a capital.
            if !self.typing {
                self.scroll = 0.;
            }
        }
        self.held = held;
        if (held == 0 || released) && self.pressed.is_none() {
            self.chord = None;
        }
    }

    /// Nothing is held any more: the window lost the keys, so no look-up or held list stays behind.
    pub fn forget(&mut self) {
        self.clear_press();
        if !self.typing {
            self.scroll = 0.;
        }
    }

    pub fn clear_press(&mut self) {
        self.hover = None;
        self.held = 0;
        self.chord = None;
        self.pressed = None;
    }

    /// A key let go: the plain key that looked itself up ends its look-up. It is matched by its cap, since a key let go
    /// while Shift is held names its shifted symbol, `!` for 1. True when it did.
    pub fn release(&mut self, key: &str, us: Option<&str>) -> bool {
        let cap = self
            .keyboard
            .as_ref()
            .and_then(|keyboard| keyboard.cap_of(key, us));
        if cap.is_none() || self.pressed != cap {
            return false;
        }
        self.pressed = None;
        self.chord = None;
        true
    }

    /// A rebuilt keyboard replaces the old one; a looked-up chord or hovered binding named a cap of the old one, so it
    /// ends. Its bindings are what the search finds, so the query is ranked again.
    pub fn set_keyboard(&mut self, keyboard: Option<SheetKeyboard>) {
        self.bindings.epoch = self.bindings.epoch.wrapping_add(1);
        self.bindings.inspect = None;
        self.bindings.over = None;
        self.keyboard = keyboard;
        self.chord = None;
        self.pressed = None;
        self.hover = None;
        self.rerank();
    }

    /// Looks up a chord on the keyboard without running it: true when the key named a cap and the sheet took it.
    pub fn look_up(&mut self, key: &str, us: Option<&str>, held: u8) -> bool {
        let Some(cap) = self
            .keyboard
            .as_ref()
            .and_then(|keyboard| keyboard.cap_of(key, us))
        else {
            return false;
        };
        self.held = held;
        self.chord = Some(cap);
        // The looked-up chord replaces the list under the pointer, so no row stays lit from before.
        self.hover = None;
        true
    }

    /// The highlighted result was picked: a word narrowed the list, or the user clicked or navigated to it. The
    /// keyboard's search opens on every binding with none picked, and lights a row's keys only once one is.
    pub fn chosen(&self) -> bool {
        !self.query.is_empty() || self.browsed
    }

    /// Over a keyboard the results read in the rest list's groups: the group of the best match first, each group's
    /// rows in rank. The search opened on no words keeps the rest list's order.
    pub(super) fn group_results(&mut self) {
        if self.keyboard.is_none() {
            return;
        }
        let last = SHEET_GROUPS.len();
        let group = |row: &Candidate| group_of(&row.action).unwrap_or(last);
        if self.query.is_empty() {
            let actions = || SHEET_GROUPS.iter().flat_map(|group| group.actions.iter());
            let at = |row: &Candidate| actions().position(|action| *action == row.action);
            self.ranked
                .sort_by_key(|row| (group(row), at(row).unwrap_or(usize::MAX)));
            return;
        }
        let mut order: Vec<usize> = Vec::new();
        for row in &self.ranked {
            if !order.contains(&group(row)) {
                order.push(group(row));
            }
        }
        self.ranked
            .sort_by_key(|row| order.iter().position(|at| *at == group(row)));
    }

    /// Keep the preset's preferred order and context-only shortcuts. Complete each row from the
    /// dispatcher, including built-in alternatives omitted by the compact presentation budget.
    pub(super) fn live(&self, all: &mut Vec<Candidate>) {
        let Some(keyboard) = self.keyboard.as_ref() else {
            return;
        };
        for bound in &keyboard.bound {
            let action = action_group(&bound.action);
            let mut keys = canonical(&keyboard.faces[bound.cap], bound.mask);
            if bound.pair() {
                keys = format!("{keys} {keys}");
            }
            if let Some(row) = all.iter_mut().find(|row| row.action == action) {
                // Capital letters, named punctuation and explicit modifiers can spell the same chord.
                let drawn = spell(&keys);
                if row
                    .keys
                    .split(" / ")
                    .any(|alt| alt == keys || spell(alt) == drawn)
                {
                    continue;
                }
                if !row.keys.is_empty() {
                    row.keys.push_str(" / ");
                }
                row.keys.push_str(&keys);
            } else {
                all.push(Candidate {
                    label: Text::data(bound.label.clone()),
                    keys,
                    action: action.to_owned(),
                    ..Default::default()
                });
            }
        }
    }

    /// Keep both spellings searchable. Show a shifted symbol and its physical chord only
    /// once, preferring the physical keys unless the query specifically found the symbol.
    pub(in crate::g2::settings_pages) fn row_keys<'a>(
        &self,
        row: &'a Candidate,
        query: &str,
    ) -> Cow<'a, str> {
        let Some(board) = self.keyboard.as_ref().filter(|_| row.keys.contains(" / ")) else {
            return Cow::Borrowed(&row.keys);
        };
        let mut parts: Vec<_> = row.keys.split(" / ").collect();
        let query = query.trim().to_lowercase();
        for b in board
            .bound
            .iter()
            .filter(|b| b.mask & SHIFT != 0 && action_group(&b.action) == row.action)
        {
            let face = &board.faces[b.cap];
            if face.shifted.is_empty() {
                continue;
            }
            let physical = canonical(face, b.mask);
            if !parts.contains(&physical.as_str()) {
                continue;
            }
            for mask in [b.mask, b.mask & !SHIFT] {
                let mut words: Vec<&str> = held_words(mask);
                words.push(&face.shifted);
                let alias = words.join(" + ");
                if let Some(i) = parts.iter().position(|part| spell(part) == alias) {
                    if !query.is_empty()
                        && parts[i].to_lowercase().contains(&query)
                        && !physical.contains(&query)
                    {
                        parts.retain(|part| *part != physical);
                    } else {
                        parts.remove(i);
                    }
                }
            }
        }
        if !query.is_empty()
            && let Some(at) = parts
                .iter()
                .position(|alt| alt.to_lowercase().contains(&query))
        {
            let matched = parts.remove(at);
            parts.push(matched);
        }
        Cow::Owned(parts.join(" / "))
    }

    /// The heading result `index` opens: over a keyboard, the group of each group's first result.
    pub fn result_head(&self, index: usize) -> Option<Option<usize>> {
        self.keyboard.as_ref()?;
        let group = |at: usize| group_of(&self.ranked[at].action);
        let first = index < self.ranked.len() && (index == 0 || group(index) != group(index - 1));
        first.then(|| group(index))
    }

    /// The headings' height over the first `count` results.
    pub(in crate::g2::settings_pages) fn headed(&self, count: usize) -> f32 {
        let indices = 0..count.min(self.ranked.len());
        if self.is_palette() {
            return indices
                .filter(|index| self.palette_head(*index).is_some())
                .map(palette_heading_height)
                .sum();
        }
        indices
            .filter(|index| self.result_head(*index).is_some())
            .map(result_heading)
            .sum()
    }
}

/// A row's keys as a list draws them: the group's keycaps, and over a keyboard the caps' own spelling.
pub(super) fn spelled(
    keys: &str,
    keycaps: Option<&KeycapSnapshot>,
    rtl: bool,
    keyboard: bool,
) -> String {
    if !keyboard {
        return keycaps::chord(keys, keycaps, rtl);
    }
    let words = spell(&keycaps::chord(keys, keycaps, false));
    if rtl && !words.is_empty() {
        isolate_ltr(&words)
    } else {
        words
    }
}

#[cfg(test)]
#[test]
fn an_unbound_shortcut_stays_empty_in_rtl() {
    assert!(spelled("", None, true, true).is_empty());
}
