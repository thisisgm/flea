//! Fold by source heading so locale changes and asynchronous refreshes keep the user's choice.
use super::*;
use crate::rail::geometry::Point;
use flea::ui_logic_rail_places::order::Heading;
use foldhash::HashSet;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "disclosure/audit_tests.rs"]
pub(crate) mod audit_tests;

/// Folded plugin titles kept past the drawn ones, so a plugin that comes back is still folded.
const ABSENT: usize = 32;

#[cfg(test)]
thread_local! {
    /// Sections, headings and rows looked at, for the scaling proof.
    pub(crate) static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn look() {
    LOOKS.with(|looks| looks.set(looks.get() + 1));
}

/// The rows each drawn section hides, in section order; none while the section is open.
pub(super) type Hidden = Vec<Option<Vec<RailEntry>>>;

/// The headings the user folded, apart from whether a section has any rows to hide now.
#[derive(Default)]
pub(super) struct Folded {
    choice: HashSet<Heading>,
    pub(super) hidden: Hidden,
}

impl Folded {
    fn rows(&self, index: usize) -> Option<&Vec<RailEntry>> {
        self.hidden.get(index)?.as_ref()
    }

    /// Takes the newest rows out of every folded section.
    pub(super) fn hide(&mut self, sections: &mut [RailSection]) -> Hidden {
        if self.choice.len() > sections.len() + ABSENT {
            let drawn: HashSet<&Heading> = sections.iter().map(|s| &s.heading).collect();
            self.choice
                .retain(|heading| matches!(heading, Heading::Key(_)) || drawn.contains(heading));
        }
        sections
            .iter_mut()
            .map(|s| {
                self.choice
                    .contains(&s.heading)
                    .then(|| std::mem::take(&mut s.rows))
            })
            .collect()
    }
}

impl Producer {
    /// Every current row, folded or not, in section order. Sidebar indices still use `entries()`.
    pub(crate) fn all_entries(&self) -> impl Iterator<Item = &RailEntry> {
        self.sections
            .iter()
            .enumerate()
            .flat_map(|(at, section)| self.folded.rows(at).unwrap_or(&section.rows))
    }

    /// Opens the `at`th of `all_entries()`. A folded row opens without taking the cursor, as it is not drawn.
    pub(crate) fn activate_listed(&mut self, mut at: usize, cx: &mut Context<Self>) {
        let mut first = 0;
        for (index, section) in self.sections.iter().enumerate() {
            let hidden = self.folded.rows(index);
            let rows = hidden.unwrap_or(&section.rows);
            if let Some(entry) = rows.get(at) {
                if hidden.is_none() {
                    self.activate(first + at, cx);
                } else if !entry.invalid_record() {
                    self.open_entry(entry.clone(), cx);
                }
                return;
            }
            at -= rows.len();
            first += section.rows.len();
        }
    }

    pub(crate) fn expandable(&self, index: usize) -> bool {
        #[cfg(test)]
        look();
        self.sections.get(index).is_some_and(|section| {
            !self.provider.drawn[index].heading.is_empty()
                && !self.folded.rows(index).unwrap_or(&section.rows).is_empty()
        })
    }

    pub(super) fn heading_at(&self, position: gpui::Point<gpui::Pixels>) -> Option<usize> {
        let point = Point {
            x: position.x.into(),
            y: position.y.into(),
        };
        self.laid
            .borrow()
            .headers
            .iter()
            .find(|h| h.hit.contains(point))
            .map(|h| h.section)
            .filter(|i| self.expandable(*i))
    }

    pub(super) fn press_heading(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.heading_at(position) else {
            return false;
        };
        self.toggle_heading(index, cx);
        true
    }

    pub(crate) fn toggle_heading(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.expandable(index) {
            return;
        }
        let mut sections = self.sections.clone();
        let mut hidden = std::mem::take(&mut self.folded.hidden);
        hidden.resize(sections.len(), None);
        let section = &mut sections[index];
        self.model
            .borrow_mut()
            .animate_fold(&section.heading, index, cx);
        if let Some(rows) = hidden[index].take() {
            section.rows = rows;
            self.folded.choice.remove(&section.heading);
        } else {
            hidden[index] = Some(std::mem::take(&mut section.rows));
            self.folded.choice.insert(section.heading.clone());
        }
        self.publish_sections(sections, hidden, cx);
        let mut model = self.model.borrow_mut();
        // Keep a pointer toggle anchored, even if it changed the cursor's flat index.
        model.reveal_cursor = false;
        model.folds.anchored = true;
        model.mark_pressed = None;
        model.reorder = None;
        model.drop_target = None;
        if model.cursor.is_none() && model.heading_cursor.is_none() {
            model.heading_cursor = Some(index);
        }
        cx.notify();
    }

    fn focus_heading(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut model = self.model.borrow_mut();
        model.pointer_focus = false;
        model.cursor = None;
        model.heading_cursor = Some(index);
        model.reveal_cursor = true;
        cx.notify();
    }

    /// The heading at `index`, or the closest one above it, or else below it, that can fold.
    fn nearest_heading(&self, index: usize) -> Option<usize> {
        let end = self.sections.len();
        std::iter::once(index)
            .chain((0..index.min(end)).rev())
            .chain(index + 1..end)
            .find(|i| self.expandable(*i))
    }

    /// The heading that holds the cursor, while it can still fold.
    fn heading(&self) -> Option<usize> {
        let held = self.model.borrow().heading_cursor;
        held.filter(|i| self.expandable(*i))
    }

    /// After a refresh the heading cursor stays on a heading that is painted as focused, or leaves the headings.
    pub(super) fn settle_heading(&mut self, held: Option<usize>) {
        let next = held.and_then(|index| self.nearest_heading(index));
        let mut model = self.model.borrow_mut();
        model.reveal_cursor |= next.is_some() && next != held && !model.folds.anchored;
        model.heading_cursor = next;
    }

    /// Cursor actions walk the headings while one holds the cursor, and reach one when no row is drawn.
    pub(super) fn heading_step(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        let next = match (self.heading(), action) {
            (Some(_), "cursorDown") => return self.heading_key("down", cx),
            (Some(_), "cursorUp") => return self.heading_key("up", cx),
            _ if self.count() > 0 => None,
            (_, "cursorUp" | "cursorLast") => self.nearest_heading(self.sections.len()),
            _ => self.nearest_heading(0),
        };
        if let Some(index) = next {
            self.focus_heading(index, cx);
        }
        next.is_some()
    }

    /// The section that draws the row under the cursor, or the first one when no row holds it.
    fn cursor_section(&self) -> usize {
        let mut end = 0;
        self.cursor()
            .and_then(|row| {
                self.sections.iter().position(|section| {
                    end += section.rows.len();
                    row < end
                })
            })
            .unwrap_or(0)
    }

    /// Left reaches the current section without adding stops to ordinary row navigation.
    pub(crate) fn heading_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.heading() else {
            let next = (key == "left")
                .then(|| self.nearest_heading(self.cursor_section()))
                .flatten();
            if let Some(index) = next {
                self.focus_heading(index, cx);
            }
            return next.is_some();
        };
        match key {
            "up" | "down" => {
                let next = if key == "up" {
                    (0..index).rev().find(|i| self.expandable(*i))
                } else {
                    (index + 1..self.sections.len()).find(|i| self.expandable(*i))
                };
                if let Some(i) = next {
                    self.focus_heading(i, cx);
                }
            }
            "enter" | "space" => self.toggle_heading(index, cx),
            "left" => {
                if !self.sections[index].rows.is_empty() {
                    self.toggle_heading(index, cx);
                }
            }
            "right" => {
                if self.sections[index].rows.is_empty() {
                    self.toggle_heading(index, cx);
                }
                if !self.sections[index].rows.is_empty() {
                    let first = self.sections[..index].iter().map(|s| s.rows.len()).sum();
                    self.set_cursor(first, cx);
                }
            }
            _ => return false,
        }
        self.model.borrow_mut().pointer_focus = false;
        self.model.borrow_mut().reveal_cursor = true;
        cx.notify();
        true
    }
}
