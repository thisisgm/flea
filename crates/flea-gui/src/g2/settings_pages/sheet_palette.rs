//! Command Palette candidate assembly, category headings, cursor movement, and activation.
use super::{HighlightRun, Sheet, Sources};
use crate::g2::context_menus::keycaps;
use flea::i18n::I18n;
use flea::keys::{actions, presentation, user, Context as KeyContext, UNBOUND_ACTIONS};
use flea::ui_logic_context_menus::inventory;
use flea::ui_logic_settings_pages::{
    palette::{self, Eligibility, SheetMode},
    sheet::{self, Candidate, Decision},
    sheetkeys::step_cursor,
    Text,
};
use flea::ui_logic_trash_browser::host as trash_host;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::g2::settings_pages) enum PaletteScroll {
    Selection,
    // The wheel can move the viewport independently of the selected row.
    Wheel,
}

// Off-sheet GUI listing actions that stay bound in keys.toml and belong in the Command Palette.
const OFF_SHEET_ACTIONS: &[&str] = &[
    "print",
    "openInPlace",
    "closeInPlace",
    "tabPrevious",
    "tabNext",
];

// Unbound ids supplied by the file or Trash context menu (as a row or flyout leaf);
// global and background-only unbound commands stay in section 0 so populated folders expose them.
fn file_or_trash_menu_governed(id: &str) -> bool {
    inventory::INVENTORY
        .iter()
        .any(|spec| spec.action == id && (spec.kinds.contains('F') || spec.kinds.contains('T')))
        || matches!(
            id,
            "copyRelative"
                | "copyName"
                | "copyStem"
                | "copyUri"
                | "copyQuoted"
                | "pasteLink"
                | "pasteAbsoluteLink"
                | "pasteHardLink"
                | "compressPassword"
                | "tag1"
                | "tag2"
                | "tag3"
                | "tag4"
                | "tag5"
                | "tag6"
                | "tag7"
                | "clearTags"
        )
}

/// Canonical chord string (e.g. `ctrl-p`) for `action` in `preset`, never display-spelled `Ctrl+P`.
fn canonical_key_for(preset: &str, action: &str) -> String {
    let hint = presentation::hint_for(preset, action);
    if !hint.is_empty() {
        return hint.to_owned();
    }
    presentation::row_for(preset, action, None).map_or_else(String::new, |row| row.keys.to_owned())
}

impl Sheet {
    pub(in crate::g2::settings_pages) fn palette_row_key(row: &Candidate) -> String {
        let target = match row.section {
            0 => &row.action,
            1 => &row.menu_action,
            2 => row
                .place
                .as_ref()
                .map_or("", |place| place.identity.as_str()),
            _ => &row.path,
        };
        format!("palette:{}:{target}", row.section)
    }

    pub fn new_palette(
        preset: &str,
        catalog: Arc<I18n>,
        sources: Sources,
        eligibility: Eligibility,
    ) -> Self {
        let mut sheet = Self::new_palette_deferred(preset, catalog, sources, eligibility);
        sheet.requery();
        sheet
    }

    pub(crate) fn new_palette_deferred(
        preset: &str,
        catalog: Arc<I18n>,
        sources: Sources,
        eligibility: Eligibility,
    ) -> Self {
        let mut sheet = Self::new_unranked(preset, catalog, sources);
        sheet.mode = SheetMode::Palette;
        sheet.browsed = true;
        sheet.eligibility = eligibility;
        sheet
    }

    pub fn is_palette(&self) -> bool {
        self.mode == SheetMode::Palette
    }

    /// Whether `action` can execute from the Command Palette in the current mode.
    pub(super) fn palette_allows_action(&self, action: &str) -> bool {
        if action.is_empty() || action == "commandPalette" {
            return false;
        }
        if self.eligibility.has(Eligibility::IN_TRASH) {
            return trash_host::sheet_action(action);
        }
        match action {
            "toggleFilterPin" => return self.eligibility.has(Eligibility::HAS_FILTER),
            "nextJumpMatch" | "prevJumpMatch" => {
                return self.eligibility.has(Eligibility::HAS_JUMP)
            }
            "extThumbs" => return self.eligibility.has(Eligibility::HAS_EXT_THUMBS),
            "updateFlea" => return self.eligibility.has(Eligibility::HAS_UPDATE),
            _ => {}
        }
        user::goto_path(action).is_some()
            || user::is_plugin_id(action)
            || actions::available_in(action, KeyContext::Listing)
    }

    /// Builds all executable candidates for the Command Palette with live shortcuts and eligibility.
    pub(in crate::g2::settings_pages) fn palette_candidates(&self) -> Vec<Candidate> {
        let mut all: Vec<Candidate> = sheet::action_candidates(&self.rows)
            .into_iter()
            .filter(|row| self.palette_allows_action(&row.action))
            .collect();
        if self.eligibility.has(Eligibility::HAS_STOP_JOB) {
            all.push(Candidate {
                label: Text::Key("palette.action.stop_job"),
                action: "stopJob".into(),
                ..Default::default()
            });
        }
        for &action in OFF_SHEET_ACTIONS {
            if !self.palette_allows_action(action) || all.iter().any(|row| row.action == action) {
                continue;
            }
            let keys = canonical_key_for(&self.preset, action);
            if keys.is_empty() {
                continue;
            }
            let label = user::builtin_label(action)
                .map_or_else(|| action.to_owned(), |key| self.catalog.tr(key));
            all.push(Candidate {
                label: Text::data(label),
                keys,
                section: 0,
                action: action.to_owned(),
                ..Default::default()
            });
        }
        // Include other-preset listing built-ins plus non-file/background unbound commands in section 0;
        // file/Trash menu-governed UNBOUND_ACTIONS stay on live menu_candidates.
        if !self.eligibility.has(Eligibility::IN_TRASH) {
            for id in actions::builtin_ids() {
                if !self.palette_allows_action(id)
                    || all.iter().any(|row| row.action == id)
                    || (UNBOUND_ACTIONS.iter().any(|row| row.action == id)
                        && file_or_trash_menu_governed(id))
                {
                    continue;
                }
                if let Some(label_key) = user::builtin_label(id)
                    && canonical_key_for(&self.preset, id).is_empty()
                {
                    all.push(Candidate {
                        label: Text::Key(label_key),
                        section: 0,
                        action: id.to_owned(),
                        ..Default::default()
                    });
                }
            }
        }
        all.extend(
            sheet::menu_candidates(&self.sources.menus, |action| {
                canonical_key_for(&self.preset, action)
            })
            .into_iter()
            .filter(|row| row.parent_action != "sort"),
        );
        self.extend_places_and_recents(&mut all);
        for candidate in &mut all {
            match candidate.label.key() {
                Some("menu.row.make_executable") => {
                    candidate.label = Text::Key("palette.action.make_executable");
                }
                Some("menu.row.sort") => {
                    candidate.label = Text::Key("palette.action.sort");
                }
                Some("menu.sort.default") => {
                    candidate.label = Text::Key("palette.action.sort_default");
                }
                _ => {}
            }
            candidate.keys = keycaps::chord(&candidate.keys, self.keycaps.as_ref(), false);
            if candidate.section == 0
                && !candidate.disabled
                && let Some(reason) = self.eligibility.unavailable_reason(&candidate.action)
            {
                candidate.disabled = true;
                candidate.reason = Text::Key(reason);
            }
        }
        self.strip_taken(&mut all);
        self.append_custom(&mut all);
        all
    }

    pub(super) fn relabel_palette_runs(&mut self) {
        if !self.is_palette() {
            self.palette_runs.clear();
            return;
        }
        let query = self.query.as_str();
        let blank = query.trim().is_empty();
        self.palette_runs = self
            .ranked
            .iter()
            .zip(&self.drawn)
            .map(|(row, keys)| {
                if blank {
                    return (Vec::new(), Vec::new());
                }
                let label = row.label.resolve(&self.catalog);
                let label_runs = palette::highlight_runs(&label, query);
                let key_runs = if label_runs.is_empty() {
                    palette::highlight_runs(keys, query)
                } else {
                    Vec::new()
                };
                (label_runs, key_runs)
            })
            .collect();
    }

    /// Cached `(label_runs, key_runs)` for ranked palette row `index`.
    pub fn palette_highlight(&self, index: usize) -> (&[HighlightRun], &[HighlightRun]) {
        self.palette_runs
            .get(index)
            .map_or((&[], &[]), |(label, keys)| {
                (label.as_slice(), keys.as_slice())
            })
    }

    /// Category heading key when browsing the Command Palette with an empty query.
    pub fn palette_head(&self, index: usize) -> Option<&'static str> {
        if !self.is_palette() || !self.query.trim().is_empty() || index >= self.ranked.len() {
            return None;
        }
        let key = palette::category_key(&self.ranked[index]);
        if index == 0 || palette::category_key(&self.ranked[index - 1]) != key {
            Some(key)
        } else {
            None
        }
    }

    /// Moves the Command Palette highlight by `delta`, wrapping cleanly at both ends.
    pub fn step_palette(&mut self, delta: i64) {
        let count = self.ranked.len() as i64;
        if count <= 0 {
            self.cursor = 0;
            return;
        }
        // After a device left, the cursor already rests on the row below it.
        let delta = delta - i64::from(!self.browsed && delta > 0);
        self.cursor = step_cursor(self.cursor as i64, delta, count) as usize;
        self.hover = None;
        self.palette_scroll = PaletteScroll::Selection;
        self.moved = true;
        self.browsed = true;
    }

    /// Moves the results highlight by a page `delta`, clamping at the list ends.
    pub fn page_results(&mut self, delta: i64) {
        let count = self.ranked.len();
        if count == 0 {
            self.cursor = 0;
            return;
        }
        self.cursor = (self.cursor as i64 + delta).clamp(0, (count - 1) as i64) as usize;
        self.hover = None;
        self.palette_scroll = PaletteScroll::Selection;
        self.moved = true;
        self.browsed = true;
    }

    /// Executes the highlighted Command Palette row if eligible; live busy state is checked on dispatch.
    pub fn activate_palette(&mut self) -> bool {
        let Some(row) = self.ranked.get(self.cursor) else {
            return false;
        };
        if !self.browsed || row.disabled {
            return false;
        }
        let decided = sheet::dispatch(row);
        if matches!(decided, Decision::Disabled | Decision::Nothing) {
            return false;
        }
        self.decided = Some(decided);
        self.requests.push(super::super::seams::Request::Close);
        true
    }

    pub(super) fn palette_key_action(&mut self, key: &str, text: &str) {
        match key {
            "Escape" => self.requests.push(super::super::seams::Request::Close),
            "Up" => self.step_palette(-1),
            "Down" => self.step_palette(1),
            "Return" | "Enter" => {
                self.activate_palette();
            }
            "Backspace" => {
                if !self.query.is_empty() {
                    self.query.pop();
                    self.requery();
                }
            }
            _ if flea::ui_logic_settings_pages::sheetkeys::is_printable(text) => {
                self.query.push_str(text);
                self.requery();
            }
            _ => {}
        }
    }

    pub(super) fn reranked_cursor(
        &self,
        selected: Option<&Candidate>,
        kept: Option<usize>,
        cursor: usize,
        device: bool,
    ) -> usize {
        if self.is_palette() && !(device && kept.is_none()) {
            let was_disabled = selected.is_some_and(|row| row.disabled);
            return kept
                .filter(|&i| was_disabled || !self.ranked[i].disabled)
                .unwrap_or(self.cursor);
        }
        kept.unwrap_or_else(|| cursor.min(self.ranked.len().saturating_sub(1)))
    }

    pub(super) fn extend_places_and_recents(&self, all: &mut Vec<Candidate>) {
        all.extend(sheet::place_candidates(&self.sources.rail));
        all.extend(sheet::recent_candidates(
            &self.sources.recent,
            &self.sources.home,
        ));
    }
}
