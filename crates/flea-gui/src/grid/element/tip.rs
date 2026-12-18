//! GridTile.qml nameTip: the whole name under a hovered tile whose caption Flea elided, on the surface plate with a muted hairline frame.
use super::Drawn;
use crate::{
    grid::geometry::{Metrics, Rect},
    row::{filename, shown_name},
};
use gpui::{px, Font, GlyphRun, Hsla, IndentAdjustment, LineFragment, Pixels, TextRun, Window};
use std::ops::Range;

/// The tip as the last frame laid it out, in grid pixels; its lines are shaped once per name, size and widest plate.
pub struct Tip {
    pub listing: usize,
    pub name: String,
    pub rect: Rect,
    pub line: f32,
    size: Pixels,
    most: f32,
    natural: f32,
    rtl: bool,
    pub lines: Vec<GlyphRun>,
}

impl Tip {
    fn line_x(&self, run: &GlyphRun, gap: f32) -> f32 {
        if self.rtl {
            (self.rect.width - gap - f32::from(run.line().width)).max(gap)
        } else {
            gap
        }
    }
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

/// The widest plate the grid fits: two minimum cells, less a gap each side of the view when the view has room for one.
fn limit(metrics: &Metrics, view_width: f32) -> (f32, f32) {
    let margin = if view_width > 4. * metrics.gap {
        metrics.gap
    } else {
        0.
    };
    let width = (metrics.min_cell * 2.)
        .min(view_width - 2. * margin)
        .max(1.);
    (width, margin)
}

/// Lays the tip out under the tile's painted label, centred on its cell and kept inside the view: the name's own width plus a gap each side, capped at two minimum cells.
pub fn prepare(
    kept: Option<Tip>,
    drawn: &Drawn,
    name: &str,
    metrics: &Metrics,
    view: (f32, f32),
    font: &Font,
    window: &Window,
) -> Tip {
    let (listing, cell, label_bottom) = (
        drawn.listing,
        drawn.cell,
        drawn.caption.y + drawn.painted.height,
    );
    let (view_width, view_height) = view;
    let (most, margin) = limit(metrics, view_width);
    let size = px(metrics.caption);
    let gap = metrics.gap;
    let shaped = kept.filter(|tip| tip.name == name && tip.size == size && tip.most == most);
    let (lines, line, natural, rtl) = match shaped {
        Some(tip) => (tip.lines, tip.line, tip.natural, tip.rtl),
        None => {
            let name = shown_name(name);
            let rtl = filename::is_rtl(&name);
            let path = name.contains('/');
            let extension = (rtl && !path).then(|| filename::extension(&name)).flatten();
            let token = extension.map(|extension| filename::suffix_group(&name, extension));
            let label = if path {
                filename::display_path(&name)
            } else {
                filename::display_with_suffix(&name, rtl, token).0
            };
            let full = run(&label, font, size, window);
            let natural = f32::from(full.line().width);
            let width = (natural + 2. * gap).min(most) - 2. * gap;
            let line = f32::from(full.line().ascent + full.line().descent).ceil();
            let mut ranges = wrap(&name, font, size, width, window);
            let suffix = extension.zip(token).map(|(extension, token)| {
                if token == extension || run(token, font, size, window).line().width > px(width) {
                    extension
                } else {
                    token
                }
            });
            let suffix_at = suffix.map_or(name.len(), |suffix| name.len() - suffix.len());
            if let Some(suffix) = suffix {
                if let Some(split) = ranges.iter().position(|range| range.end > suffix_at) {
                    if ranges[split].end < name.len()
                        && run(suffix, font, size, window).line().width <= px(width)
                    {
                        ranges[split].end = suffix_at;
                        ranges.truncate(split + 1);
                        ranges.push(suffix_at..name.len());
                    }
                }
            }
            let lines = ranges
                .into_iter()
                .filter_map(|range| {
                    let text = name[range.clone()].trim_end();
                    if text.is_empty() {
                        return None;
                    }
                    let label = if path {
                        filename::display_path(text)
                    } else if range.start >= suffix_at {
                        filename::display_with_suffix(text, rtl, Some(text)).0
                    } else {
                        let fragment = text
                            .get(suffix_at - range.start..)
                            .filter(|tail| !tail.is_empty())
                            .map(|tail| {
                                if Some(tail) == extension {
                                    filename::suffix_group(text, tail)
                                } else {
                                    tail
                                }
                            });
                        filename::display_with_suffix(text, rtl, fragment).0
                    };
                    Some(run(&label, font, size, window))
                })
                .collect();
            (lines, line, natural, rtl)
        }
    };
    let width = (natural + 2. * gap).min(most);
    let height = lines.len() as f32 * line + gap;
    let centred = cell.x + ((cell.width - width) / 2.).round();
    let x = centred
        .min((view_width - margin - width).floor())
        .max(margin.min(view_width - width).max(0.));
    // A tip that would run past the bottom of the view sits above the label instead.
    let below = label_bottom + metrics.hairline;
    let above = drawn.painted.y - metrics.hairline - height;
    let y = if below + height <= view_height {
        below
    } else {
        above.min(view_height - height)
    };
    let rect = Rect {
        x,
        y: y.max(0.),
        width,
        height,
    };
    Tip {
        listing,
        name: name.to_owned(),
        rect,
        line,
        size,
        most,
        natural,
        rtl,
        lines,
    }
}

pub(super) fn paint(
    tip: &Tip,
    origin: gpui::Point<gpui::Pixels>,
    gap: f32,
    ink: &super::Ink,
    window: &mut Window,
) {
    let plate = super::paint::bounds_of(origin, tip.rect);
    window.paint_layer(|window| {
        window.paint_quad(gpui::fill(plate, ink.background));
        window.paint_quad(gpui::outline(
            plate,
            ink.muted_frame,
            gpui::BorderStyle::Solid,
        ));
        window.with_content_mask(Some(gpui::ContentMask { bounds: plate }), |window| {
            for (at, run) in tip.lines.iter().enumerate() {
                let top = plate.origin.y + px(gap / 2. + at as f32 * tip.line);
                let _ = window.paint_glyph_run(
                    gpui::point(
                        plate.origin.x + px(tip.line_x(run, gap)),
                        super::paint::tip_baseline(run, top, tip.line, window),
                    ),
                    run,
                    ink.foreground,
                );
            }
        });
    });
}

#[cfg(test)]
#[path = "tip_tests.rs"]
mod tests;
