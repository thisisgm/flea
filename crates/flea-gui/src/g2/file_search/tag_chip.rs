//! Search strip tag chip: paints a colour dot and resolved tag label when showing a tag query (#340).
use super::{paint_line, Words, CARET_GAP, CARET_W, ELLIPSIS, GAP, HEIGHT, MARK, PAD_X};
use crate::list::Typeface;
use flea::ui_logic_rail_places::{tagnames::SearchTagChip, tags::DOT_SIZE};
use gpui::{
    fill, point, px, quad, size, App, BorderStyle, Bounds, ContentMask, Corners, Edges, GlyphRun,
    Hsla, Pixels, TextRun, Window,
};

const CHIP_PAD_X: f32 = 7.;
const CHIP_GAP: f32 = 6.;
const CHIP_H: f32 = 22.;
const CHIP_TAIL_GAP: f32 = 7.;

pub(super) struct PreparedChip {
    pub slot: usize,
    pub label: GlyphRun,
    pub rest: Option<GlyphRun>,
    pub chip_w: f32,
    pub total_w: f32,
}

pub(super) fn prepare(
    words: &Words,
    scale: f32,
    (width, note_w, way_w): (f32, Pixels, Pixels),
    typeface: &Typeface,
    window: &Window,
) -> Option<PreparedChip> {
    if words.typing {
        return None;
    }
    let SearchTagChip { slot, label, rest } = words.tag_chip.as_ref()?;
    let query_x = (PAD_X + MARK + GAP) * scale;
    let way_x = width - PAD_X * scale - f32::from(way_w);
    let max_w =
        (way_x - query_x - f32::from(note_w) - (CARET_GAP + CARET_W + 2. * GAP) * scale).max(0.);
    let chrome_w = (2. * CHIP_PAD_X + DOT_SIZE + CHIP_GAP) * scale;
    let mut label_run = shape(label, typeface.caption, typeface, window);
    let mut chip_w = chrome_w + f32::from(label_run.line().width);
    if chip_w > max_w {
        let ellipsis = f32::from(
            shape(ELLIPSIS, typeface.caption, typeface, window)
                .line()
                .width,
        );
        let clipped = right_elide(&label_run, label, (max_w - chrome_w).max(0.), ellipsis);
        label_run = shape(&clipped, typeface.caption, typeface, window);
        chip_w = (chrome_w + f32::from(label_run.line().width)).min(max_w);
    }
    let tail_gap = CHIP_TAIL_GAP * scale;
    let rest_run = if rest.is_empty() || max_w <= chip_w + tail_gap {
        None
    } else {
        let full = shape(rest, typeface.body, typeface, window);
        let room = max_w - chip_w - tail_gap;
        if f32::from(full.line().width) <= room {
            Some(full)
        } else {
            let ellipsis = f32::from(
                shape(ELLIPSIS, typeface.body, typeface, window)
                    .line()
                    .width,
            );
            let clipped = right_elide(&full, rest, room, ellipsis);
            Some(shape(&clipped, typeface.body, typeface, window))
        }
    };
    let total_w = (chip_w
        + rest_run
            .as_ref()
            .map_or(0., |run| tail_gap + f32::from(run.line().width)))
    .min(max_w);
    Some(PreparedChip {
        slot: *slot,
        label: label_run,
        rest: rest_run,
        chip_w,
        total_w,
    })
}

pub(super) fn paint(
    chip: &PreparedChip,
    x: Pixels,
    top: Pixels,
    height: f32,
    foreground: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let scale = height / HEIGHT;
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    let chip_h = (CHIP_H * scale).min((height - 4.).max(16.));
    let chip_y = top + px(((height - chip_h) / 2.).round());
    let radius = px((chip_h / 2.).min(6. * scale));
    let clip = Bounds::new(point(x, top), size(px(chip.total_w), px(height)));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        let pill = Bounds::new(point(x, chip_y), size(px(chip.chip_w), px(chip_h)));
        window.paint_quad(quad(
            pill,
            Corners::all(radius),
            foreground.opacity(0.08),
            Edges::all(px(1.)),
            foreground.opacity(0.14),
            BorderStyle::Solid,
        ));
        let dot_d = (DOT_SIZE * scale).round();
        let mut dot_ink = theme.tag_menu_inks[chip.slot.min(6)];
        dot_ink.a = 1.;
        let dot = Bounds::new(
            point(
                x + px((CHIP_PAD_X * scale).round()),
                chip_y + px(((chip_h - dot_d) / 2.).round()),
            ),
            size(px(dot_d), px(dot_d)),
        );
        window.paint_quad(fill(dot, dot_ink).corner_radii(px(dot_d / 2.)));
        let label_x = x + px((CHIP_PAD_X + DOT_SIZE + CHIP_GAP) * scale);
        paint_line(&chip.label, label_x, chip_y, foreground, chip_h, window);
        if let Some(rest) = &chip.rest {
            let rest_x = x + px(chip.chip_w + CHIP_TAIL_GAP * scale);
            paint_line(rest, rest_x, top, foreground, height, window);
        }
    });
}

/// The advance each byte of the text starts, all of a cluster's on its first byte, whichever way the run reads.
fn advances(line: &gpui::LineLayout, text: &str) -> Vec<f32> {
    let glyphs = line.runs.iter().flat_map(|run| &run.glyphs);
    let mut edges: Vec<(f32, usize)> = glyphs
        .map(|glyph| (glyph.position.x.into(), glyph.index))
        .collect();
    // A right-to-left run lists its glyphs from its right end.
    edges.sort_unstable_by(|left, right| left.0.total_cmp(&right.0));
    let ends = edges.iter().skip(1).map(|edge| edge.0);
    let ends = ends.chain([line.width.into()]);
    let mut advances = vec![0.; text.len()];
    for ((start, index), end) in edges.iter().zip(ends) {
        #[cfg(test)]
        elide_tests::count_step();
        if let Some(advance) = advances.get_mut(*index) {
            *advance += end - start;
        }
    }
    advances
}

/// How many bytes of whole characters fit `room` beside the ellipsis, read from one end of the text to the other.
fn fitting(
    chars: impl Iterator<Item = (usize, char)>,
    advances: &[f32],
    room: f32,
    ellipsis: f32,
) -> usize {
    let (mut width, mut bytes) = (0., 0);
    for (at, ch) in chars {
        #[cfg(test)]
        elide_tests::count_step();
        // A cluster's advance stands on its first byte, so its later characters add nothing.
        width += advances[at..at + ch.len_utf8()].iter().sum::<f32>();
        if width + ellipsis > room {
            break;
        }
        bytes += ch.len_utf8();
    }
    bytes
}

fn right_elide(full: &GlyphRun, text: &str, room: f32, ellipsis: f32) -> String {
    if room <= ellipsis {
        return ELLIPSIS.to_owned();
    }
    let advances = advances(full.line(), text);
    let keep = fitting(text.char_indices(), &advances, room, ellipsis);
    format!("{}{ELLIPSIS}", text[..keep].trim_end())
}

/// A caption run cut at its tail to `room`, or empty where not even the ellipsis fits.
pub(super) fn fit(
    full: GlyphRun,
    text: &str,
    room: f32,
    size: Pixels,
    typeface: &Typeface,
    window: &Window,
) -> GlyphRun {
    if f32::from(full.line().width) <= room + 0.5 {
        return full;
    }
    let ellipsis = f32::from(shape(ELLIPSIS, size, typeface, window).line().width);
    if room < ellipsis {
        return shape("", size, typeface, window);
    }
    shape(
        &right_elide(&full, text, room, ellipsis),
        size,
        typeface,
        window,
    )
}

pub(super) fn shape(text: &str, size: Pixels, typeface: &Typeface, window: &Window) -> GlyphRun {
    let run = TextRun {
        len: text.len(),
        font: typeface.font.clone(),
        ..Default::default()
    };
    GlyphRun::new(window.text_system().layout_line(text, size, &[run], None))
}

fn left_elide(full: &GlyphRun, text: &str, room: f32, ellipsis: f32) -> String {
    let advances = advances(full.line(), text);
    let keep = fitting(text.char_indices().rev(), &advances, room, ellipsis);
    format!("{ELLIPSIS}{}", &text[text.len() - keep..])
}

/// A caption run cut at its head to `room` with the text it draws, or empty where it has no room at all.
pub(super) fn fit_tail(
    full: GlyphRun,
    text: &str,
    room: f32,
    size: Pixels,
    typeface: &Typeface,
    window: &Window,
) -> (GlyphRun, String) {
    let text = if room > 0. {
        let ellipsis = f32::from(shape(ELLIPSIS, size, typeface, window).line().width);
        left_elide(&full, text, room, ellipsis)
    } else {
        String::new()
    };
    (shape(&text, size, typeface, window), text)
}

#[cfg(test)]
impl super::Prepared {
    pub fn has_chip(&self) -> bool {
        self.chip.is_some()
    }
}

#[cfg(test)]
#[path = "elide_tests.rs"]
mod elide_tests;
