//! Fold by source heading so locale changes and asynchronous refreshes keep the user's choice.
use super::*;
use crate::rail::geometry::Point;

#[cfg(test)]
mod tests;

impl Producer {
    /// Listing actions need the latest rows even under folded headings. Keep
    /// section order for mount lookup; sidebar indices still use `entries()`.
    pub(crate) fn all_entries(&self) -> impl Iterator<Item = &RailEntry> {
        self.sections.iter().flat_map(|section| {
            self.collapsed
                .iter()
                .find(|hidden| hidden.heading == section.heading)
                .unwrap_or(section)
                .rows
                .iter()
        })
    }

    pub(crate) fn expandable(&self, index: usize) -> bool {
        self.sections.get(index).is_some_and(|s| {
            !self.provider.drawn[index].heading.is_empty()
                && (!s.rows.is_empty() || self.collapsed.iter().any(|h| h.heading == s.heading))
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
        let section = &mut sections[index];
        self.model
            .borrow_mut()
            .animate_fold(&section.heading, index, cx);
        if let Some(at) = self
            .collapsed
            .iter()
            .position(|s| s.heading == section.heading)
        {
            section.rows = self.collapsed.swap_remove(at).rows;
        } else {
            self.collapsed.push(RailSection {
                heading: section.heading.clone(),
                rows: std::mem::take(&mut section.rows),
            });
        }
        self.publish_sections(sections, cx);
        let mut model = self.model.borrow_mut();
        // Keep a pointer toggle anchored, even if it changed the cursor's flat index.
        model.reveal_cursor = false;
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

    /// Left reaches the current section without adding stops to ordinary row navigation.
    pub(crate) fn heading_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let current = self.model.borrow().heading_cursor;
        let Some(index) = current else {
            if key != "left" {
                return false;
            }
            let Some(mut row) = self.cursor() else {
                if let Some(i) = (0..self.sections.len()).find(|i| self.expandable(*i)) {
                    self.focus_heading(i, cx);
                    return true;
                }
                return false;
            };
            for (i, section) in self.sections.iter().enumerate() {
                if row < section.rows.len() {
                    if !self.expandable(i) {
                        return false;
                    }
                    self.focus_heading(i, cx);
                    return true;
                }
                row -= section.rows.len();
            }
            return false;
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
