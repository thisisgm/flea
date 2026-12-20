//! Keyboard navigation follows the active side and the last explicit selection.
use super::{pages, Kind, Panel, Press, Request, Side, SECTIONS};
use flea::ui_logic_settings_pages::rows::{step_row, Row};

impl Panel {
    /// A write can reorder the rows, as a moved or toggled column does: the cursor keeps its row, and a held grip
    /// keeps the row it was pressed on, or lets go when that row is gone, so its release never moves another row.
    pub(super) fn follow(&mut self, old: &[Row]) {
        let at = |id: &str| {
            self.rows
                .iter()
                .position(|row| !id.is_empty() && row.id == id)
        };
        self.cursor = old
            .get(self.cursor)
            .and_then(|row| at(&row.id))
            .unwrap_or_else(|| self.cursor.min(self.rows.len().saturating_sub(1)));
        // A favourite's id is its place in the list, so its stored path tells it apart after a move.
        self.grip = self.grip.and_then(|(index, from)| {
            let held = old.get(index)?;
            let rows = &self.rows;
            let at = rows
                .iter()
                .position(|row| row.id == held.id && row.value == held.value)?;
            Some((at, from))
        });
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

    pub(in crate::g2::settings_pages) fn open_search(&mut self) {
        self.query = Some(String::new());
        self.hit = 0;
        self.results_scroll = 0.;
        self.bump_generation();
    }

    pub(in crate::g2::settings_pages) fn close_search(&mut self) {
        self.query = None;
        self.results.clear();
        self.bump_generation();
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
        if key == "tab" {
            self.side = if self.side == Side::Rail {
                Side::Pane
            } else {
                Side::Rail
            };
            return;
        }
        if text == "/" {
            self.open_search();
            return;
        }
        let row = self.rows.get(self.cursor).cloned();
        let favourite =
            self.side == Side::Pane && row.as_ref().is_some_and(|row| row.kind == Kind::Favourite);
        let movable = self.side == Side::Pane && row.as_ref().is_some_and(pages::column_grip);
        // Shift+J and Shift+K by key, since a layout or a synthetic press can hand over the unshifted "j" as the text.
        let letter = if matches!(text, "J" | "K") { text } else { key };
        if (favourite || movable) && shift && matches!(letter, "j" | "k" | "J" | "K") {
            let down = letter.eq_ignore_ascii_case("j");
            return self.press(self.cursor, Press::Drag(if down { 1 } else { -1 }));
        }
        if favourite && (text == "x" || key == "delete") {
            return self.press(self.cursor, Press::Remove);
        }
        match (key, text) {
            ("down", _) | (_, "j") => self.move_cursor(1),
            ("up", _) | (_, "k") => self.move_cursor(-1),
            ("right", _) | (_, "l") if self.side == Side::Pane => self.step(self.cursor, 1),
            ("left", _) | (_, "h") if self.side == Side::Pane => self.step(self.cursor, -1),
            ("enter" | "space", _) if self.side == Side::Rail => self.side = Side::Pane,
            ("enter", _) => self.activate(self.cursor),
            // Space toggles a check or a master, and never walks a choice.
            ("space", _)
                if row.is_some_and(|row| matches!(row.kind, Kind::Check | Kind::Group)) =>
            {
                self.activate(self.cursor)
            }
            _ => {}
        }
    }
}
