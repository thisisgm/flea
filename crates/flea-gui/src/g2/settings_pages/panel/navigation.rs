//! Keyboard navigation follows the active side and the last explicit selection.
use super::{pages, Kind, Panel, Press, Request, Side, SECTIONS};
use flea::ui_logic_settings_pages::rows::{first_row, focusable, last_row, step_row, Row};

/// Keeps a retained cursor on a focusable row, advancing to the next enabled stop (or previous) when a row disables.
pub(super) fn nearest_focusable(rows: &[Row], at: usize) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let at = at.min(rows.len() - 1);
    if focusable(&rows[at]) {
        return at;
    }
    let next = step_row(rows, at, 1);
    if focusable(&rows[next]) {
        return next;
    }
    let prev = step_row(rows, at, -1);
    if focusable(&rows[prev]) {
        return prev;
    }
    first_row(rows)
}

/// Normalizes a search landing off unavailable or inert Check controls while keeping intentional Hints.
pub(super) fn search_cursor(rows: &[Row], at: usize) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let at = at.min(rows.len() - 1);
    if !rows[at].available || (rows[at].kind == Kind::Check && rows[at].inert) {
        nearest_focusable(rows, at)
    } else {
        at
    }
}

impl Panel {
    /// A rebuild can reorder the rows, as a moved column does here or in another window: the cursor keeps its row, and a
    /// held grip keeps the row it was pressed on or lets go of one that left or that results cover, so a release never
    /// moves another row.
    pub(super) fn follow(&mut self, old: &[Row]) {
        let found = |index: usize| {
            let was = old.get(index).filter(|row| !row.id.is_empty())?;
            // A favourite's id is its place in the list, so its stored path tells it apart.
            self.rows.iter().position(|row| {
                row.id == was.id && (row.favourite.is_none() || row.value == was.value)
            })
        };
        // A held favourite is followed to any slot, but only while one row alone stores its path.
        let held = |index: usize| {
            let was = old.get(index)?;
            if was.kind != Kind::Favourite {
                return found(index);
            }
            let sole = |rows: &[Row]| {
                let same = |row: &Row| row.kind == Kind::Favourite && row.value == was.value;
                let at = rows.iter().position(same)?;
                (!rows[at + 1..].iter().any(same)).then_some(at)
            };
            sole(old).and_then(|_| sole(&self.rows))
        };
        let last = self.rows.len().saturating_sub(1);
        let grip = self
            .grip
            .filter(|_| !self.searching())
            .and_then(|(index, grab)| Some((held(index)?, grab)));
        let was_focusable = old.get(self.cursor).is_some_and(focusable);
        let cursor = found(self.cursor).unwrap_or(self.cursor.min(last));
        let disabled_control = self
            .rows
            .get(cursor)
            .is_some_and(|row| !row.available || (row.kind == Kind::Check && row.inert));
        let next = if was_focusable || disabled_control {
            nearest_focusable(&self.rows, cursor)
        } else {
            cursor
        };
        let relocated = next != cursor;
        self.cursor = next;
        self.grip = grip;
        if relocated {
            if self.side == Side::Pane {
                self.reveal();
            } else {
                self.pending_reveal = true;
            }
        }
    }

    fn enter_pane(&mut self) {
        self.side = Side::Pane;
        if std::mem::take(&mut self.pending_reveal) {
            self.reveal();
        }
    }

    /// A grip pressed `y` down the pane's content, held by how far from its row's middle the press landed.
    pub(in crate::g2::settings_pages) fn hold_grip(&mut self, index: usize, y: f32) {
        let heights = self.heights();
        let above: f32 = heights.iter().take(index).sum();
        let middle = above + heights.get(index).map_or(0., |height| height / 2.);
        self.grip = Some((index, y - middle));
    }

    /// A held grip released `y` down the pane's content: its row takes the place of the row its middle lands on.
    pub(in crate::g2::settings_pages) fn drop_grip(&mut self, y: f32) {
        let Some((index, grab)) = self.grip.take() else {
            return;
        };
        let mut foot = 0.;
        let heights = self.heights();
        let passed = heights.iter().take_while(|height| {
            foot += **height;
            foot <= y - grab
        });
        let rows = passed.count() as isize - index as isize;
        self.press(index, Press::Drag(rows));
    }

    fn move_cursor(&mut self, delta: isize) {
        if self.side == Side::Rail {
            let at = pages::section_index(self.section) as isize;
            let to = (at + delta).clamp(0, SECTIONS.len() as isize - 1) as usize;
            self.show_section(SECTIONS[to].id);
            return;
        }
        self.cursor = step_row(&self.rows, self.cursor, delta);
        self.reveal();
    }

    pub(super) fn row_visible(&self, index: usize) -> bool {
        if self.pane.1 <= 0. {
            return true;
        }
        let heights = self.heights();
        let (Some(row), Some(&height)) = (self.rows.get(index), heights.get(index)) else {
            return false;
        };
        let group = self
            .group_layouts
            .get(index)
            .copied()
            .unwrap_or_else(|| super::geometry::GroupLayoutKind::default_for(row));
        let top: f32 = heights.iter().take(index).sum();
        let (band_top, band_bottom) =
            super::geometry::actionable_band(row, top, height, group, self.scale);
        let visible_top = band_top.max(self.scroll);
        let visible_bottom = band_bottom.min(self.scroll + self.pane.1);
        (visible_bottom - visible_top) >= (band_bottom - band_top).min(self.pane.1) - 0.5
    }

    pub(in crate::g2::settings_pages) fn open_search(&mut self) {
        // Results cover the rows, so a held grip has no row to land on.
        self.grip = None;
        self.leave_tag_edit();
        self.query = Some(String::new());
        self.hit = 0;
        self.reset_results_layout();
        self.bump_generation();
    }

    pub(in crate::g2::settings_pages) fn close_search(&mut self) {
        self.query = None;
        self.results.clear();
        self.bump_generation();
    }

    /// Resolves key and text for `Panel::key`, using US-position fallback on non-Latin layouts when not searching.
    pub(crate) fn key_input(
        &self,
        event: &gpui::KeyDownEvent,
        held: gpui::Modifiers,
        mirrored: bool,
    ) -> (String, String) {
        use crate::window::input::{read_inputs, reading};
        let stroke = &event.keystroke;
        let key = reading(&stroke.key, mirrored).to_owned();
        let raw = reading(stroke.key_char.as_deref().unwrap_or(""), mirrored);
        if self.query.is_some()
            || event.prefer_character_input
            || matches!(raw, "/" | "x" | "j" | "k" | "h" | "l" | "J" | "K")
        {
            return (key, raw.to_owned());
        }
        let fallback = read_inputs(event, held, mirrored)
            .into_iter()
            .flatten()
            .find_map(|input| {
                let non_shift =
                    input.modifiers & (flea::keys::CONTROL | flea::keys::ALT | flea::keys::SUPER);
                (non_shift == 0
                    && matches!(input.text, "/" | "x" | "j" | "k" | "h" | "l" | "J" | "K"))
                .then_some(input.text)
            });
        (key, fallback.unwrap_or(raw).to_owned())
    }

    pub(in crate::g2::settings_pages) fn reveal_if_hidden(&mut self) -> bool {
        if self.side == Side::Pane && !self.row_visible(self.cursor) {
            self.reveal();
            true
        } else {
            false
        }
    }

    fn activate_or_reveal(&mut self) {
        if self.side == Side::Pane
            && self.rows.get(self.cursor).is_some_and(|row| {
                focusable(row)
                    && (self.section == "places"
                        || row.kind == Kind::HiddenDevice
                        || (row.kind == Kind::Group && !row.action.is_empty()))
            })
            && self.reveal_if_hidden()
        {
            return;
        }
        self.activate(self.cursor);
    }

    fn step_or_reveal(&mut self, direction: i32) {
        if self.side == Side::Pane
            && self.section == "places"
            && self.rows.get(self.cursor).is_some_and(|row| {
                focusable(row) && row.kind == Kind::Choice && !row.values.is_empty()
            })
            && self.reveal_if_hidden()
        {
            return;
        }
        self.step(self.cursor, direction);
    }

    /// One key press in GPUI's key names; every key stops here, so nothing reaches the listing behind the panel.
    pub fn key(&mut self, key: &str, text: &str, shift: bool) {
        if self.query.is_some() {
            return self.search_key(key, text);
        }
        if key == "escape" {
            if let Some(parent) = pages::parent_section(self.section) {
                return self.show_section(parent);
            }
            return self.requests.push(Request::Close);
        }
        if matches!(key, "tab" | "backtab") {
            if self.side == Side::Rail {
                self.enter_pane();
            } else {
                self.side = Side::Rail;
            }
            return;
        }
        if text == "/" {
            self.open_search();
            return;
        }
        let row = self.rows.get(self.cursor).cloned();
        let pane = self.side == Side::Pane;
        let favourite = pane && row.as_ref().is_some_and(|row| row.kind == Kind::Favourite);
        let tag_row = pane && row.as_ref().is_some_and(|row| row.kind == Kind::TagName);
        let movable = favourite || pane && row.as_ref().is_some_and(pages::column_grip);
        // Shift+J and Shift+K by key, since a layout or a synthetic press can hand over the unshifted "j" as the text.
        let letter = if matches!(text, "J" | "K") { text } else { key };
        if movable && shift && matches!(letter, "j" | "k" | "J" | "K") {
            if favourite && self.reveal_if_hidden() {
                return;
            }
            let down = letter.eq_ignore_ascii_case("j");
            return self.press(self.cursor, Press::Drag(if down { 1 } else { -1 }));
        }
        if favourite && (text == "x" || key == "delete") {
            if self.reveal_if_hidden() {
                return;
            }
            return self.press(self.cursor, Press::Remove);
        }
        if tag_row && key == "f2" {
            if self.reveal_if_hidden() {
                return;
            }
            return self.begin_tag_edit(self.cursor);
        }
        if tag_row
            && (text == "x" || key == "delete")
            && let Some(row) = &row
            && !row.value.is_empty()
        {
            if self.reveal_if_hidden() {
                return;
            }
            return self.reset_tag_name(row.index);
        }
        match (key, text) {
            ("down", _) | (_, "j") => self.move_cursor(1),
            ("up", _) | (_, "k") => self.move_cursor(-1),
            ("home", _) => {
                if self.side == Side::Rail {
                    self.show_section(SECTIONS[0].id);
                } else {
                    self.cursor = first_row(&self.rows);
                    self.reveal();
                }
            }
            ("end", _) => {
                if self.side == Side::Rail {
                    self.show_section(SECTIONS[SECTIONS.len() - 1].id);
                } else {
                    self.cursor = last_row(&self.rows);
                    self.reveal();
                }
            }
            ("right", _) | (_, "l") if self.side == Side::Pane => self.step_or_reveal(1),
            ("left", _) | (_, "h") if self.side == Side::Pane => self.step_or_reveal(-1),
            ("enter" | "space", _) if self.side == Side::Rail => self.enter_pane(),
            ("enter", _) => self.activate_or_reveal(),
            // Space toggles a check or a master, activates a hidden-drive Show row, and never walks a choice.
            ("space", _)
                if row.as_ref().is_some_and(|row| {
                    matches!(row.kind, Kind::Check | Kind::Group | Kind::HiddenDevice)
                }) =>
            {
                self.activate_or_reveal()
            }
            _ => {}
        }
    }
}
