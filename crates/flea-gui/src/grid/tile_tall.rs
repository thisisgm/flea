//! Captions in tall scripts: cluster widths read from shaping, and a line pitch their stacked marks clear.
use super::{Shaping, Tile};
use crate::{
    grid::captions::{Widths, CELLS},
    row::unit_cells,
};
use foldhash::HashMap;
use gpui::{Hsla, Pixels, TextRun, Window};
use unicode_segmentation::UnicodeSegmentation;

/// Shaped widths count in this many parts of a cell, so a cluster rounds up by a hair and never by a cell.
const PARTS: usize = 64;
/// Noto Khmer draws 1.45 of its size from the deepest common subscript to the tallest mark, so its lines sit this far apart.
const TALL_PITCH: f32 = 1.6;

// A cluster's advance in parts of a cell, rounded up so a line of them never passes its label.
fn parts(width: f32, advance: f32) -> usize {
    (width.max(0.) * PARTS as f32 / advance).ceil() as usize
}

// Right-to-left scripts reorder cursor positions inside a line, so mixed names measure clusters alone.
fn is_rtl(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0590..=0x08FF | 0x200F | 0x202B | 0x202E | 0x2067 | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF
    )
}

/// Runs `with` on the widths a tall name shapes to, or on plain cells when the face has no advance to count by.
pub(super) fn with_widths<R>(
    name: &str,
    shaping: &Shaping,
    window: &Window,
    with: impl FnOnce(&Widths) -> R,
) -> R {
    let text = window.text_system();
    let advance = text
        .advance(text.resolve_font(&shaping.font), shaping.size, '0')
        .map_or(0., |advance| f32::from(advance.width));
    if advance <= 0. {
        return with(&CELLS);
    }
    let make_run = |len| TextRun {
        len,
        font: shaping.font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let mut widths: HashMap<&str, usize> = HashMap::default();
    let mut bidi = name.chars().any(is_rtl);
    if !bidi {
        let line = text.layout_line(name, shaping.size, &[make_run(name.len())], None);
        for (at, unit) in name
            .grapheme_indices(true)
            .filter(|unit| !unit.1.is_ascii())
        {
            let span = f32::from(line.x_for_index(at + unit.len()) - line.x_for_index(at));
            if span < 0. {
                bidi = true;
                break;
            }
            let width = parts(span, advance);
            let kept = widths.entry(unit).or_default();
            *kept = width.max(*kept);
        }
    }
    if bidi {
        widths.clear();
        for unit in name.graphemes(true).filter(|unit| !unit.is_ascii()) {
            if widths.contains_key(unit) {
                continue;
            }
            let single = text.layout_line(unit, shaping.size, &[make_run(unit.len())], None);
            widths.insert(unit, parts(f32::from(single.width), advance));
        }
    }
    with(&Widths {
        cell: PARTS,
        of: &|unit| {
            widths
                .get(unit)
                .copied()
                .unwrap_or_else(|| unit_cells(unit) * PARTS)
        },
    })
}

impl Tile {
    /// The step from one caption line to the next: the board's own, or a tall script's while two such lines still end inside `room`.
    pub fn pitch(&self, board: f32, size: Pixels, room: f32) -> f32 {
        if self.tall && self.lines.len() > 1 {
            (f32::from(size) * TALL_PITCH).min(room / 2.).max(board)
        } else {
            board
        }
    }
}

#[cfg(test)]
#[path = "tile_tall_tests.rs"]
mod tests;
