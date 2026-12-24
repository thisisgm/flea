use super::{Mark, NameInk};
use gpui::{GlyphRun, LineLayout, Pixels};
use std::{cell::OnceCell, sync::Arc};

/// One row's shaped cells as glyph runs whose tiles the window keeps; colour is chosen at paint, so the cursor reshapes nothing.
pub struct Prepared {
    pub label: String,
    pub shaped_label: Option<String>,
    pub rtl: bool,
    pub size_text: String,
    pub date_text: String,
    pub created_text: String,
    pub location: GlyphRun,
    pub name: GlyphRun,
    /// A link row's name and its target, split from `name` so each takes its own ink.
    pub link: Option<[GlyphRun; 2]>,
    pub size: GlyphRun,
    pub date: GlyphRun,
    pub created: GlyphRun,
    pub mode: GlyphRun,
    pub kind: GlyphRun,
    pub mark: Mark,
    pub ink: NameInk,
    /// The match run's byte range in shaped_label, or label when no controls were inserted.
    pub run: Option<(usize, usize)>,
    /// Matched byte ranges in the same label as run.
    pub letters: Vec<(usize, usize)>,
    pub washes: Vec<(Pixels, Pixels)>,
    /// The name with its run in bold, shaped the first time the cursor rests on this row.
    pub bold: OnceCell<GlyphRun>,
    pub(crate) width_sensitive: bool,
    pub(crate) name_inset: usize,
}

impl Default for Prepared {
    fn default() -> Self {
        let empty = Arc::new(LineLayout::default());
        Self {
            label: String::new(),
            shaped_label: None,
            rtl: false,
            size_text: String::new(),
            date_text: String::new(),
            created_text: String::new(),
            location: GlyphRun::new(Arc::clone(&empty)),
            name: GlyphRun::new(Arc::clone(&empty)),
            link: None,
            size: GlyphRun::new(Arc::clone(&empty)),
            date: GlyphRun::new(Arc::clone(&empty)),
            created: GlyphRun::new(Arc::clone(&empty)),
            mode: GlyphRun::new(Arc::clone(&empty)),
            kind: GlyphRun::new(empty),
            mark: Mark::File,
            ink: NameInk::Foreground,
            run: None,
            letters: Vec::new(),
            washes: Vec::new(),
            bold: OnceCell::new(),
            width_sensitive: false,
            name_inset: 0,
        }
    }
}
