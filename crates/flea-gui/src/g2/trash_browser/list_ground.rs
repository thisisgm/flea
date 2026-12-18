//! Which ground a Trash row draws under its text, read from the paint state the pane last wrote.
use super::board::{HOVER, WASH};
use super::list::ListPaint;
use crate::palette::Selection;
use gpui::Hsla;

/// The inks one painted row takes: its ground, then its text and its fallback glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowInks {
    pub ground: Option<Hsla>,
    pub text: Hsla,
    pub icon: Hsla,
}

impl ListPaint {
    /// The marked cursor row's rung and accent edge, drawn only while the list has the keyboard.
    pub fn edge_at(&self, index: usize) -> bool {
        // TrashView.qml grounds marked rows only, so a cursor row v unmarked draws no rung (EY-388).
        index == self.cursor && self.edge && self.line(index).is_some_and(|line| line.marked)
    }

    /// The row's ground: the cursor rung while the list has the keyboard, the grey cursor while the keys are away, the marked plate, or the pointer wash.
    pub fn ground(&self, index: usize) -> Option<Hsla> {
        let marked = self.line(index).is_some_and(|line| line.marked);
        if self.edge_at(index) {
            Some(self.ink.accent.opacity(WASH))
        } else if marked && index == self.cursor && self.away {
            Some(self.ink.foreground.opacity(crate::list::GREY_CURSOR))
        } else if marked {
            Some(self.ink.mark_fill)
        } else if self.hover_wash && self.hover == Some(index) {
            Some(self.ink.foreground.opacity(HOVER))
        } else {
            None
        }
    }

    /// Whether the row draws the marked plate: marked, off the rung, and not the grey away cursor.
    pub fn marked_plate_at(&self, index: usize) -> bool {
        let marked = self.line(index).is_some_and(|line| line.marked);
        marked && !self.edge_at(index) && !(index == self.cursor && self.away)
    }

    pub(super) fn name_ink(&self, index: usize, text: Hsla, hidden: Hsla) -> Hsla {
        if self.ground(index).is_none()
            && self
                .line(index)
                .is_some_and(|line| crate::row::is_hidden_name(&line.name))
        {
            hidden
        } else {
            text
        }
    }

    /// A marked plate takes the resolved selection fill, ink and glyph, so a light plate never carries light text.
    pub(crate) fn row_inks(
        &self,
        index: usize,
        selection: &Selection,
        foreground: Hsla,
    ) -> RowInks {
        if self.marked_plate_at(index) {
            RowInks {
                ground: Some(selection.fill),
                text: selection.ink,
                icon: selection.icon,
            }
        } else {
            RowInks {
                ground: self.ground(index),
                text: foreground,
                icon: self.ink.foreground,
            }
        }
    }
}
