//! GridTile.qml nameTip: the whole name under a hovered tile whose caption Flea elided, on the surface plate with a muted hairline frame.
use super::Drawn;
use crate::grid::geometry::{Metrics, Rect};
use gpui::{px, Font, GlyphRun, Hsla, IndentAdjustment, LineFragment, Pixels, TextRun, Window};
use std::ops::Range;

/// The tip as the last frame laid it out, in grid pixels; its lines are shaped once per name and size.
pub struct Tip {
    pub listing: usize,
    pub name: String,
    pub rect: Rect,
    pub line: f32,
    size: Pixels,
    natural: f32,
    pub lines: Vec<GlyphRun>,
}

fn run(text: &str, font: &Font, size: Pixels, window: &Window) -> GlyphRun {
    let style = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    GlyphRun::new(window.text_system().layout_line(text, size, &[style], None))
}

fn wrap(name: &str, font: &Font, size: Pixels, width: f32, window: &Window) -> Vec<Range<usize>> {
    if name.is_empty() {
        return Vec::new();
    }
    let mut wrapper = window.text_system().line_wrapper(font.clone(), size);
    let fragments = [LineFragment::text(name)];
    let mut lines = Vec::new();
    let mut start = 0;
    // GPUI wraps in logical byte order, including when the glyphs paint right to left.
    for end in wrapper
        .wrap_line(&fragments, px(width.max(1.)), IndentAdjustment::NoIndent)
        .map(|boundary| boundary.ix)
        .chain(std::iter::once(name.len()))
    {
        lines.push(start..end);
        start = end;
    }
    lines
}

/// Lays the tip out under the tile's painted label, centred on its cell: the name's own width plus a gap each side, capped at two minimum cells.
pub fn prepare(
    kept: Option<Tip>,
    drawn: &Drawn,
    name: &str,
    metrics: &Metrics,
    font: &Font,
    window: &Window,
) -> Tip {
    let (listing, cell, label_bottom) = (
        drawn.listing,
        drawn.cell,
        drawn.caption.y + drawn.painted.height,
    );
    let size = px(metrics.caption);
    let gap = metrics.gap;
    let shaped = kept.filter(|tip| tip.name == name && tip.size == size);
    let (lines, line, natural) = match shaped {
        Some(tip) => (tip.lines, tip.line, tip.natural),
        None => {
            let full = run(name, font, size, window);
            let natural = f32::from(full.line().width);
            let width = (natural + 2. * gap).min(metrics.min_cell * 2.) - 2. * gap;
            let line = f32::from(full.line().ascent + full.line().descent).ceil();
            let lines = wrap(name, font, size, width, window)
                .into_iter()
                .map(|range| name[range].trim_end())
                .filter(|text| !text.is_empty())
                .map(|text| run(text, font, size, window))
                .collect();
            (lines, line, natural)
        }
    };
    let width = (natural + 2. * gap).min(metrics.min_cell * 2.);
    let height = lines.len() as f32 * line + gap;
    let rect = Rect {
        x: cell.x + ((cell.width - width) / 2.).round(),
        y: label_bottom + metrics.hairline,
        width,
        height,
    };
    Tip {
        listing,
        name: name.to_owned(),
        rect,
        line,
        size,
        natural,
        lines,
    }
}

#[cfg(test)]
#[path = "tip_tests.rs"]
mod tests;
