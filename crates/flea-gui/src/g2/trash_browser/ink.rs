//! Theme roles for the Trash strip, column header and rows.
use crate::list::Palette;
use gpui::{Hsla, Pixels};

/// The listing palette with the window's mixed chrome surface and compositor radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub(crate) controls: crate::controls::Colors,
    pub background: Hsla,
    pub surface: Hsla,
    pub metadata: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub muted_frame: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    pub mark_fill: Hsla,
    /// The marked plate's fill, ink and glyph pair, resolved against the window once per frame.
    pub(crate) selection: crate::palette::Selection,
    pub error: Hsla,
    pub radius: Pixels,
}

impl Ink {
    pub fn from_palette(palette: &Palette, chrome: Hsla, radius: Pixels) -> Self {
        Self {
            controls: palette.controls,
            background: palette.background,
            surface: chrome,
            metadata: palette.metadata,
            foreground: palette.foreground,
            muted: palette.muted,
            muted_frame: palette.muted_frame,
            accent: palette.accent,
            accent_frame: palette.accent_frame,
            mark_fill: palette.marked,
            selection: palette.selection,
            error: palette.error,
            radius,
        }
    }

    /// Board `.fb --hair`: foreground at 12%.
    pub fn hair(&self) -> Hsla {
        self.foreground.opacity(super::board::HAIR)
    }
    /// Controls under 24 take half the compositor radius.
    pub fn small_radius(&self) -> Pixels {
        self.radius / 2.
    }
    /// The cursor's edge, drawn in the accent frame.
    pub fn edge(&self) -> Hsla {
        self.controls.focus
    }
}
