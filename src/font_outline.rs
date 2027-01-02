//! Decodable glyph outline verification backed by `swash` for SVG fallback font validation.
use swash::scale::{outline::Outline, ScaleContext};
use swash::{tag_from_bytes, FontRef, Metrics};

const MAX_OUTLINE_POINTS: usize = 8192;
const VERIFY_PX: f32 = 64.0;

/// Validates font header metrics against `swash`'s signed descender negation and bounds.
pub fn checked_metrics(font: FontRef<'_>) -> Option<Metrics> {
    // Swash negates signed descenders when it loads these tables.
    for (tag, offset) in [(b"hhea", 6), (b"vhea", 6), (b"OS/2", 70)] {
        if font
            .table(tag_from_bytes(tag))
            .and_then(|table| table.get(offset..offset + 2))
            == Some(&i16::MIN.to_be_bytes())
        {
            return None;
        }
    }
    let metrics = font.metrics(&[]);
    (metrics.glyph_count > 0 && (16..=16384).contains(&metrics.units_per_em)).then_some(metrics)
}

/// Returns `true` iff every glyph ID in `glyph_ids` decodes to a non-empty, finite, non-degenerate outline on `face_index`.
pub fn all_glyphs_have_outlines(bytes: &[u8], face_index: usize, glyph_ids: &[u16]) -> bool {
    let Some(font) = FontRef::from_index(bytes, face_index) else {
        return false;
    };
    let Some(metrics) = checked_metrics(font) else {
        return false;
    };
    let glyph_count = usize::from(metrics.glyph_count);
    let mut scale_cx = ScaleContext::new();
    let mut scaler = scale_cx.builder(font).size(VERIFY_PX).build();
    let mut outline = Outline::new();
    for &gid in glyph_ids {
        if gid == 0 || usize::from(gid) >= glyph_count {
            return false;
        }
        outline.clear();
        if !scaler.scale_outline_into(gid, &mut outline) {
            return false;
        }
        let points = outline.points();
        if points.is_empty() || outline.verbs().is_empty() || points.len() > MAX_OUTLINE_POINTS {
            return false;
        }
        if points
            .iter()
            .any(|point| !point.x.is_finite() || !point.y.is_finite())
        {
            return false;
        }
        let bounds = outline.bounds();
        if !(bounds.min.x < bounds.max.x && bounds.min.y < bounds.max.y) {
            return false;
        }
    }
    true
}
