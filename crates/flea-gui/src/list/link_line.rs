//! A link row's name and target as two glyph runs of one shaped line, so the target reads as secondary text.
use super::element::paint_line;
use crate::row::cache::Prepared;
use gpui::{GlyphRun, Hsla, LineLayout, Pixels, ShapedGlyphs, ShapedRun, Window};
use std::sync::Arc;

/// Glyphs keep their place in the whole line, so painting both halves draws exactly what one run drew.
pub(super) fn split(line: &LineLayout, at: usize) -> [GlyphRun; 2] {
    [false, true].map(|target| {
        let runs = line
            .runs
            .iter()
            .map(|run| ShapedRun {
                font_id: run.font_id,
                glyphs: run
                    .glyphs
                    .iter()
                    .filter(|glyph| (glyph.index >= at) == target)
                    .cloned()
                    .collect::<ShapedGlyphs>(),
            })
            .filter(|run| !run.glyphs.is_empty())
            .collect();
        GlyphRun::new(Arc::new(LineLayout {
            font_size: line.font_size,
            width: line.width,
            ascent: line.ascent,
            descent: line.descent,
            runs,
            len: line.len,
        }))
    })
}

/// A bold match line keeps one ink; every other link row paints its target in the row's secondary ink.
pub(super) fn paint(
    (prepared, line): (&Prepared, &GlyphRun),
    (x, top, height): (Pixels, Pixels, f32),
    (name, target): (Hsla, Hsla),
    window: &mut Window,
) {
    match &prepared.link {
        Some(halves) if std::ptr::eq(line, &prepared.name) => {
            for (half, ink) in halves.iter().zip([name, target]) {
                paint_line(half, x, top, height, ink, window);
            }
        }
        _ => paint_line(line, x, top, height, name, window),
    }
}

#[cfg(test)]
#[path = "link_line_tests.rs"]
mod tests;
