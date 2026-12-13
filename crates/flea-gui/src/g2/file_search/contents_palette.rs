//! Text, cursor and selection roles for the contents search view.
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
        }
    }
    /// The lifted block's edge, drawn in the accent frame.
    pub fn edge(&self) -> Hsla {
        self.accent_frame
    }
}
