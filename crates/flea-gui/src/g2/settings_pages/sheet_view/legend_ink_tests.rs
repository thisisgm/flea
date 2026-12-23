//! One type size for every named cap, and the rows a pair of legends really inks in the bundled face.
use super::*;
use gpui::{font, point, FontRun, PlatformTextSystem, RenderGlyphParams};
use std::{borrow::Cow, sync::Arc};

/// Every text size from 12 to 17, from the unit its smallest legends need.
fn sizes() -> impl Iterator<Item = (f32, f32)> {
    (12..=17)
        .flat_map(|text| (28 * text / 12..=56).map(move |unit| (unit as f32, text as f32 / 12.)))
}

#[test]
fn every_named_cap_shares_one_size_and_baseline_and_keeps_its_sides_clear() {
    for iso in [false, true] {
        let caps = flea::keys::physical::caps(iso);
        let named: Vec<_> = caps
            .iter()
            .filter(|cap| cap.name.chars().count() > 1)
            .collect();
        for name in ["F1", "F12", "DEL", "PRT", "SCRL", "HOME", "PGDN", "ESC"] {
            assert!(named.iter().any(|cap| cap.name == name), "{name} is gone");
        }
        for (unit, scale) in sizes() {
            let shared = legend_size("HOME", unit, scale);
            for cap in &named {
                let size = legend_size(cap.name, unit, scale);
                // One line box spans every cap between its borders, so one size stands on one baseline.
                assert_eq!(size, shared, "{} at unit {unit}", cap.name);
                let inside = cap.w * unit - CAP_GAP - 2. * BORDER;
                let side = (inside - cap.name.chars().count() as f32 * 0.6 * size) / 2.;
                assert!(side >= 2., "{} keeps {side} at unit {unit}", cap.name);
            }
        }
    }
}

struct Face(Arc<dyn PlatformTextSystem>, gpui::FontId);

impl Face {
    fn bundled() -> Self {
        let text = gpui_platform::current_platform(true).text_system();
        let bytes = include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf");
        text.add_fonts(vec![Cow::Borrowed(bytes.as_slice())])
            .unwrap();
        let id = text.font_id(&font("JetBrains Mono")).unwrap();
        Self(text, id)
    }

    /// The first inked row of a character and the row after its last, for a line drawn as `legend_line` draws it.
    fn rows(&self, ch: char, top: f32, size: f32) -> (f32, f32) {
        let text = ch.to_string();
        let run = FontRun {
            len: text.len(),
            font_id: self.1,
        };
        let line = self.0.layout_line(&text, px(size), &[run]);
        let (ascent, descent) = (f32::from(line.ascent), f32::from(line.descent));
        let baseline = (top + (line_box(size) + ascent - descent) / 2.).round();
        let params = RenderGlyphParams {
            font_id: self.1,
            glyph_id: line.runs[0].glyphs[0].id,
            font_size: px(size),
            subpixel_variant: point(0, 0),
            scale_factor: 1.,
            is_emoji: false,
            subpixel_rendering: false,
            dilation: 0,
        };
        let raster = self.0.glyph_raster_bounds(&params).unwrap();
        let (tile, alpha) = self.0.rasterize_glyph(&params, raster).unwrap();
        let wide = i32::from(tile.width) as usize;
        let inked: Vec<usize> = alpha
            .chunks(wide)
            .enumerate()
            .filter(|(_, row)| row.iter().any(|alpha| *alpha >= 32))
            .map(|(row, _)| row)
            .collect();
        let origin = baseline + i32::from(raster.origin.y) as f32;
        let (first, last) = (inked[0] as f32, inked[inked.len() - 1] as f32);
        (origin + first, origin + last + 1.)
    }
}

#[test]
fn drawn_brace_bar_and_slash_pairs_stay_off_the_border_and_each_other() {
    let face = Face::bundled();
    for (unit, scale) in sizes() {
        let inner = inner_height(unit);
        let pair = stack(unit, scale);
        let below = pair.top + line_box(pair.shifted) + pair.gap;
        for (shifted, base) in [('{', '['), ('}', ']'), ('|', '\\')] {
            let (over, under) = face.rows(shifted, pair.top, pair.shifted);
            let (from, to) = face.rows(base, below, pair.base);
            let at = format!("{shifted} over {base} at unit {unit}, scale {scale}: {pair:?}");
            assert!(over >= 2. * CLEAR, "the top clears {over}, {at}");
            assert!(from - under >= CLEAR, "the gap is {}, {at}", from - under);
            assert!(
                inner - LIP - to >= CLEAR,
                "the foot clears {}, {at}",
                inner - LIP - to
            );
        }
    }
}
