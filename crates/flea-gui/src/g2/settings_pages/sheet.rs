//! The keyboard sheet: every key of the preset in its groups, and a query that narrows them to ranked rows.
use super::seams::Request;
use crate::g2::context_menus::keycaps;
use flea::i18n::I18n;
use flea::keys::{display::KeycapSnapshot, presentation, Frontend, SHEET_GROUPS};
use flea::ui_logic_settings_pages::{
    palette::{self, Eligibility, SheetMode},
    sheet::{self, Candidate, Decision, MenuEntry, RailEntry},
    sheet_keyboard::SheetKeyboard,
    sheetkeys::{sheet_key, step_cursor, SheetKey},
};
use std::collections::HashMap;
use std::sync::Arc;

#[path = "sheet_bindings.rs"]
mod bindings;
#[path = "sheet_lookup.rs"]
mod lookup;
#[path = "sheet_palette.rs"]
mod palette_ops;
pub use bindings::{Bindings, Filter};
pub use lookup::Hover;
use lookup::{balance, Grouped};
pub(super) use palette_ops::PaletteScroll;

/// The sources a query reads. Menus, rail places and recent files are seams for the menu, rail and recents contracts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub menus: Vec<MenuEntry>,
    pub rail: Vec<RailEntry>,
    pub recent: Vec<String>,
    pub home: String,
}

/// Character-index `(start, length)` span for palette match highlighting.
pub type HighlightRun = (usize, usize);
pub(super) type RowRuns = (Vec<HighlightRun>, Vec<HighlightRun>);

pub struct Sheet {
    pub mode: SheetMode,
    pub eligibility: Eligibility,
    pub bindings: Bindings,
    pub preset: String,
    pub query: String,
    pub cursor: usize,
    pub rows: Vec<presentation::SheetRow>,
    pub ranked: Vec<Candidate>,
    pub catalog: Arc<I18n>,
    pub sources: Sources,
    pub requests: Vec<Request>,
    /// What the last Enter decided, for the host to run once the sheet closes.
    pub decided: Option<Decision>,
    /// The results' scroll, moved only as far as the highlighted row needs.
    pub scroll: f32,
    pub(super) palette_scroll: PaletteScroll,
    /// The next frame should bring the highlight into view.
    pub moved: bool,
    /// The active keyboard group, or none where its keycaps are unknown and the canonical legends draw.
    pub keycaps: Option<KeycapSnapshot>,
    // Each canonical chord the rows hold, as the group's keycaps draw it; resolved here, never in paint.
    caps: HashMap<String, String>,
    // Each ranked result's keys as drawn, isolated in a right-to-left catalog.
    drawn: Vec<String>,
    // Precomputed palette highlight runs `(label_runs, key_runs)` resolved in relabel, never in paint.
    pub(super) palette_runs: Vec<RowRuns>,
    /// The drawn keyboard, when the platform sampled the active group; none keeps the sheet as it always drew.
    pub keyboard: Option<SheetKeyboard>,
    /// The modifiers held while the sheet is open, as key-table bits.
    pub held: u8,
    /// The cap of a chord looked up with those modifiers, until they are released.
    pub chord: Option<usize>,
    /// The cap of the plain key held down to look itself up, until it is released.
    pub pressed: Option<usize>,
    /// Over a keyboard, keys look themselves up until Ctrl+F opens the search; then they type, as without one.
    pub typing: bool,
    /// Up or Down moved the highlight since the query last changed, so an empty search lights its row's keys.
    /// The palette always highlights a row, except after its device left the list until the next key or click.
    pub browsed: bool,
    /// The list row under the pointer, lit on the keyboard as a search lights its highlighted result.
    pub hover: Option<Hover>,
}

// GPUI key names to the names the sheet's key decision reads.
fn named(key: &str) -> &str {
    match key {
        "escape" => "Escape",
        "up" => "Up",
        "down" => "Down",
        "enter" => "Return",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "shift" => "Shift",
        "control" => "Control",
        "alt" => "Alt",
        "platform" => "Meta",
        other => other,
    }
}

impl Sheet {
    pub fn new(preset: &str, catalog: Arc<I18n>, sources: Sources) -> Self {
        let mut sheet = Self::new_unranked(preset, catalog, sources);
        sheet.relabel();
        sheet
    }

    pub(super) fn new_unranked(preset: &str, catalog: Arc<I18n>, sources: Sources) -> Self {
        let rows = presentation::sheet(preset, Frontend::Gui, &catalog);
        Self {
            mode: SheetMode::Shortcuts,
            eligibility: Eligibility::all_available(),
            bindings: Bindings::default(),
            preset: preset.into(),
            query: String::new(),
            cursor: 0,
            rows,
            ranked: Vec::new(),
            catalog,
            sources,
            requests: Vec::new(),
            decided: None,
            scroll: 0.,
            palette_scroll: PaletteScroll::Selection,
            moved: false,
            keycaps: None,
            caps: HashMap::new(),
            drawn: Vec::new(),
            palette_runs: Vec::new(),
            keyboard: None,
            held: 0,
            chord: None,
            pressed: None,
            typing: false,
            browsed: false,
            hover: None,
        }
    }

    /// A keyboard group switch relabels the keys and ranks the query again, keeping the rows and the highlighted result.
    pub fn set_keycaps(&mut self, keycaps: Option<KeycapSnapshot>) {
        if self.keycaps != keycaps {
            self.keycaps = keycaps;
            self.rerank();
        }
    }

    /// The keys a row's canonical chord draws on the active group.
    pub fn cap<'a>(&'a self, keys: &'a str) -> &'a str {
        self.caps.get(keys).map_or(keys, String::as_str)
    }

    /// The keys ranked result `index` draws; its candidate already carries the group's keycaps.
    pub fn result_keys(&self, index: usize) -> &str {
        self.drawn.get(index).map_or("", String::as_str)
    }

    fn relabel(&mut self) {
        let rtl = self.catalog.locale().right_to_left;
        // Over a keyboard every list spells its keys as the caps read: `ctrl-c` is CTRL + C.
        let spelled_caps = self.keyboard.is_some() || self.is_palette();
        let chord = |keys: &str, keycaps| lookup::spelled(keys, keycaps, rtl, spelled_caps);
        let rows = self
            .rows
            .iter()
            .map(|row| (row.keys.clone(), chord(&row.keys, self.keycaps.as_ref())));
        self.caps = rows.collect();
        self.drawn = self
            .ranked
            .iter()
            .map(|row| chord(&self.row_keys(row, &self.query), None))
            .collect();
        self.relabel_palette_runs();
    }

    pub fn set_catalog(&mut self, catalog: Arc<I18n>) {
        self.bindings.epoch = self.bindings.epoch.wrapping_add(1);
        self.rows = presentation::sheet(&self.preset, Frontend::Gui, &catalog);
        self.catalog = catalog;
        self.rerank();
    }

    /// Ranks the query again and keeps the highlighted result where it still ranks, picked if it was.
    pub(crate) fn rerank(&mut self) {
        self.bindings.width = None;
        let (cursor, browsed) = (self.cursor, self.browsed);
        let (scroll, palette_scroll) = (self.scroll, self.palette_scroll);
        let selected = self.ranked.get(cursor).cloned();
        let device = (selected.as_ref()).is_some_and(|row| !row.parent_action.is_empty());
        self.requery();
        let kept = selected.and_then(|selected| {
            self.ranked.iter().position(|row| {
                row.section == selected.section
                    && ((!selected.action.is_empty() && row.action == selected.action)
                        || (selected.action.is_empty()
                            && row.action.is_empty()
                            && row.menu_action == selected.menu_action
                            && row.parent_action == selected.parent_action
                            && row.path == selected.path
                            && row.place == selected.place
                            && row.rail_index == selected.rail_index))
            })
        });
        self.browsed = browsed && (kept.is_some() || (self.is_palette() && !device));
        self.cursor = kept.unwrap_or_else(|| cursor.min(self.ranked.len().saturating_sub(1)));
        self.scroll = scroll;
        self.palette_scroll = palette_scroll;
    }

    pub fn set_preset(&mut self, preset: &str) {
        if self.preset != preset {
            self.bindings.epoch = self.bindings.epoch.wrapping_add(1);
            self.bindings.width = None;
            self.preset = preset.into();
            self.rows = presentation::sheet(preset, Frontend::Gui, &self.catalog);
            self.requery();
        }
    }

    pub fn set_sources(&mut self, sources: Sources) {
        if self.sources != sources {
            self.sources = sources;
            if self.is_palette() {
                self.rerank();
            } else if self.keyboard.is_none() {
                self.requery();
            }
        }
    }

    /// The resting sheet as drawn: each group's rows in the group's own order, and the column it sits in.
    pub fn groups(&self) -> Vec<Grouped<'_>> {
        let half = self.rows.len().div_ceil(2);
        let mut used = 0;
        let mut out = Vec::new();
        for group in SHEET_GROUPS {
            let rows: Vec<_> = group
                .actions
                .iter()
                .filter_map(|action| self.rows.iter().find(|row| row.action == *action))
                .collect();
            if rows.is_empty() {
                continue;
            }
            // A group opens the second column whole once it would pass half the rows.
            let side = usize::from(used > 0 && used + rows.len() > half);
            used += rows.len();
            out.push((side, group, rows));
        }
        if self.keyboard.is_some() {
            balance(&mut out);
        }
        out
    }

    pub(super) fn all_candidates(&self) -> Vec<Candidate> {
        if self.is_palette() {
            return self.palette_candidates();
        }
        let mut all = sheet::action_candidates(&self.rows);
        // Where the platform reports a keyboard the sheet finds key bindings only, at every window size; where it
        // reports none the sheet stays the command palette it always was.
        if self.keyboard.is_none() {
            all.extend(sheet::menu_candidates(&self.sources.menus, |action| {
                presentation::hint_for(&self.preset, action).to_owned()
            }));
            self.extend_places_and_recents(&mut all);
        }
        // The query matches the keys as the active group draws them, so a typed keycap finds its row.
        for candidate in &mut all {
            candidate.keys = keycaps::chord(&candidate.keys, self.keycaps.as_ref(), false);
        }
        self.strip_taken(&mut all);
        self.live(&mut all);
        self.append_custom(&mut all);
        self.append_unbound(&mut all);
        all
    }

    fn candidates(&mut self) -> Vec<Candidate> {
        let mut all = self.all_candidates();
        self.filter_bindings(&mut all);
        all
    }

    pub(super) fn query_changed(&mut self, query: String) {
        self.query = query;
        self.requery();
    }

    pub(super) fn requery(&mut self) {
        self.hover = None;
        if self.is_palette() {
            self.ranked = palette::rank(&self.candidates(), &self.query, &self.catalog);
            self.relabel();
            self.browsed = true;
            self.cursor = self.ranked.iter().position(|r| !r.disabled).unwrap_or(0);
            self.scroll = 0.;
            self.palette_scroll = PaletteScroll::Selection;
            return;
        }
        self.ranked = if self.query.is_empty() {
            // The keyboard's search lists every binding until a word narrows it.
            if self.typing || self.keyboard.is_some() {
                self.candidates()
            } else {
                Vec::new()
            }
        } else {
            sheet::rank(&self.candidates(), &self.query, &self.catalog)
        };
        self.group_results();
        self.relabel();
        self.browsed = false;
        self.cursor = 0;
        self.scroll = 0.;
    }

    /// Keeps the highlighted result inside a list this tall, rows of this height.
    pub fn reveal(&mut self, viewport: f32, row: f32) {
        // Over a keyboard the results sit under their groups' headings, so a group's first row shows its heading too.
        let head = self.cursor as f32 * row + self.headed(self.cursor);
        let top = head + self.headed(self.cursor + 1) - self.headed(self.cursor);
        let most =
            (self.ranked.len() as f32 * row + self.headed(self.ranked.len()) - viewport).max(0.);
        self.scroll = if head < self.scroll {
            head
        } else if top + row > self.scroll + viewport {
            top + row - viewport
        } else {
            self.scroll
        }
        .clamp(0., most);
    }

    /// A click selects a shortcut or activates a command palette result.
    pub fn click(&mut self, index: usize) {
        if index < self.ranked.len() {
            self.cursor = index;
            self.browsed = true;
            if self.is_palette() {
                self.activate_palette();
            } else if self.keyboard.is_none() {
                self.key("enter", "");
            }
        }
    }

    pub fn key(&mut self, key: &str, text: &str) {
        if self.is_palette() {
            self.palette_key_action(named(key), text);
            return;
        }
        let count = self.ranked.len() as i64;
        // The keyboard's open search lists every row before a word is typed, so its list keys work on an empty query too.
        let query = if self.typing && self.query.is_empty() {
            " "
        } else {
            self.query.as_str()
        };
        match sheet_key(query, named(key), text) {
            // Over a keyboard only Escape leaves; it returns from the search to the keyboard before it closes.
            SheetKey::Close if self.keyboard.is_some() && named(key) != "Escape" => {}
            SheetKey::Close => self.requests.push(Request::Close),
            SheetKey::Up => {
                let step = -i64::from(self.chosen());
                self.cursor = step_cursor(self.cursor as i64, step, count) as usize;
                self.hover = None;
                self.moved = true;
                self.browsed = true;
            }
            SheetKey::Down => {
                let step = i64::from(self.chosen());
                self.cursor = step_cursor(self.cursor as i64, step, count) as usize;
                self.hover = None;
                self.moved = true;
                self.browsed = true;
            }
            // Over a keyboard the sheet only shows keys: Enter picks nothing to run.
            SheetKey::Activate if self.keyboard.is_some() => {}
            SheetKey::Activate => {
                if let Some(row) = self.ranked.get(self.cursor) {
                    let decided = sheet::dispatch(row);
                    if decided != Decision::Disabled {
                        self.decided = Some(decided);
                        self.requests.push(Request::Close);
                    }
                }
            }
            SheetKey::Backspace => {
                self.query.pop();
                self.requery();
            }
            SheetKey::Type => {
                self.query.push_str(text);
                self.requery();
            }
            SheetKey::Ignore => {}
        }
    }
}
