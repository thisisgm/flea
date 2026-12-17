//! Text, cursor and selection roles for the contents search view.
use crate::palette::Selection;
use gpui::Hsla;

/// The roles a contents block draws with, from the live theme at the join.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    pub foreground: Hsla,
    pub metadata: Hsla,
    pub metadata_frame: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    pub marked: Hsla,
    /// The list's selection pair, so a selected block keeps the theme's selection ink.
    pub(crate) selection: Selection,
}

impl Palette {
    /// Reads the row and caption roles from the shared window palette.
    pub fn from_list(list: &crate::list::Palette) -> Self {
        Self {
            background: list.background,
            foreground: list.foreground,
            metadata: list.metadata,
            metadata_frame: list.metadata_frame,
            muted: list.muted,
            accent: list.accent,
            accent_frame: list.accent_frame,
            marked: list.marked,
            selection: list.selection,
        }
    }
    /// The selected block's recipe before the window resolves it: the marked plate, the run wash and the theme's selection ink.
    pub(crate) fn selected(&self, run_wash: f32) -> Selection {
        Selection {
            fill: self.marked,
            matched: self.accent.opacity(run_wash),
            ..self.selection
        }
    }
    pub(super) fn name_ink(
        &self,
        row: Option<&flea::protocol::RowFacts>,
        lifted: bool,
        ink: Hsla,
        hidden: Hsla,
    ) -> Hsla {
        if !lifted && row.is_some_and(crate::row::is_hidden_row) {
            hidden
        } else {
            ink
        }
    }

    /// The lifted block's edge, drawn in the accent frame.
    pub fn edge(&self) -> Hsla {
        self.accent_frame
    }
}

#[cfg(test)]
#[path = "contents_palette_tests.rs"]
mod tests;
