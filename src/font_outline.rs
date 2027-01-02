//! Decodable glyph outline verification backed by `swash` for SVG fallback font validation.
use swash::scale::{outline::Outline, ScaleContext};
use swash::{tag_from_bytes, FontRef, Metrics};

const MAX_OUTLINE_POINTS: usize = 8192;
const VERIFY_PX: f32 = 64.0;
const MIN_HHEA_LEN: usize = 36;
const MIN_MAXP_LEN: usize = 6;
const MIN_SFNT_HEADER_LEN: usize = 12;

/// Validates `hhea.numberOfHMetrics` (`1..=numGlyphs`) and declared `hmtx` byte length before Swash advance lookup.
fn has_valid_horizontal_metrics(bytes: &[u8], font: FontRef<'_>, glyph_count: usize) -> bool {
    let Some(maxp) = font
        .table(tag_from_bytes(b"maxp"))
        .filter(|table| table.len() >= MIN_MAXP_LEN)
    else {
        return false;
    };
    let maxp_glyphs = usize::from(u16::from_be_bytes([maxp[4], maxp[5]]));
    if maxp_glyphs != glyph_count {
        return false;
    }
    let Some(hhea) = font
        .table(tag_from_bytes(b"hhea"))
        .filter(|table| table.len() >= MIN_HHEA_LEN)
    else {
        return false;
    };
    let num_hmetrics = usize::from(u16::from_be_bytes([hhea[34], hhea[35]]));
    if num_hmetrics == 0 || num_hmetrics > maxp_glyphs {
        return false;
    }
    let Some(hmtx) = font.table(tag_from_bytes(b"hmtx")) else {
        return false;
    };
    let hmtx_offset = (hmtx.as_ptr() as usize).checked_sub(bytes.as_ptr() as usize);
    if hmtx_offset.is_none_or(|off| off < MIN_SFNT_HEADER_LEN) {
        return false;
    }
    let Some(required_hmtx_len) = num_hmetrics.checked_mul(4).and_then(|long_bytes| {
        maxp_glyphs
            .checked_sub(num_hmetrics)?
            .checked_mul(2)?
            .checked_add(long_bytes)
    }) else {
        return false;
    };
    hmtx.len() >= required_hmtx_len
}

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

/// Returns `true` iff every glyph ID in `glyph_ids` has the same positive, finite horizontal advance width in font design units.
pub fn all_glyphs_fixed_pitch(bytes: &[u8], face_index: usize, glyph_ids: &[u16]) -> bool {
    let Some((&first, rest)) = glyph_ids.split_first() else {
        return false;
    };
    let Some(font) = FontRef::from_index(bytes, face_index) else {
        return false;
    };
    let Some(metrics) = checked_metrics(font) else {
        return false;
    };
    let glyph_count = usize::from(metrics.glyph_count);
    if !has_valid_horizontal_metrics(bytes, font, glyph_count) {
        return false;
    }
    if first == 0 || usize::from(first) >= glyph_count {
        return false;
    }
    let glyph_metrics = font.glyph_metrics(&[]);
    let expected = glyph_metrics.advance_width(first);
    if !expected.is_finite() || expected <= 0.0 {
        return false;
    }
    for &gid in rest {
        if gid == 0 || usize::from(gid) >= glyph_count {
            return false;
        }
        let advance = glyph_metrics.advance_width(gid);
        if !advance.is_finite() || advance != expected {
            return false;
        }
    }
    true
}
