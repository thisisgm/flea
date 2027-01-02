//! SFNT Latin glyph coverage, HarfRust cmap selection, outline/fixed-pitch verification, and OS/2 symbolic checks.
use super::{be_u16, be_u32, table_slice, TableRec};

const MIN_HEAD_LEN: usize = 54;
const MIN_MAXP_LEN: usize = 6;
const LATIN_VISIBLE_COUNT: usize = 62;
const LATIN_TOTAL_COUNT: usize = LATIN_VISIBLE_COUNT + 1;

// Exact `Cmap::best_subtable` preference order in `read-fonts 0.47.0` (used by `harfrust 0.16.2` / `usvg 0.51.0`).
const HARFRUST_CMAP_ORDER: [(u16, u16); 10] = [
    (3, 0),  // Windows Symbol (selected above all Unicode subtables; rejected below)
    (3, 10), // Windows Unicode full repertoire
    (0, 6),  // Unicode full repertoire
    (0, 4),  // Unicode 2.0 full repertoire
    (3, 1),  // Windows Unicode BMP
    (0, 3),  // Unicode 2.0 BMP
    (0, 2),  // Unicode ISO 10646
    (0, 1),  // Unicode 1.1
    (0, 0),  // Unicode 1.0
    (1, 0),  // MacRoman (rejected below)
];

/// Verifies non-symbolic OS/2 metadata, 63 distinct non-zero Latin glyph IDs in the single `cmap`
/// subtable HarfRust selects, decodable outlines on all 62 visible alphanumerics, and (when
/// `require_mono` is set) identical positive horizontal advances across all 63 Latin glyphs.
pub(super) fn verify_latin_face(
    bytes: &[u8],
    face_index: usize,
    records: &[TableRec],
    require_mono: bool,
) -> bool {
    if table_slice(bytes, records, b"DMAP").is_some() {
        return false;
    }
    if table_slice(bytes, records, b"head").is_none_or(|t| t.len() < MIN_HEAD_LEN) {
        return false;
    }
    let Some(maxp) = table_slice(bytes, records, b"maxp").filter(|t| t.len() >= MIN_MAXP_LEN)
    else {
        return false;
    };
    let Some(cmap) = table_slice(bytes, records, b"cmap").filter(|t| t.len() >= 4) else {
        return false;
    };
    if let Some(os2) = table_slice(bytes, records, b"OS/2")
        && is_symbolic_os2(os2)
    {
        return false;
    }
    let Some(num_glyphs) = be_u16(maxp, 4).map(usize::from) else {
        return false;
    };
    if num_glyphs <= LATIN_TOTAL_COUNT {
        return false;
    }
    let Some(num_subtables) = be_u16(cmap, 2).map(usize::from) else {
        return false;
    };
    let Some(recs_end) = 4usize.checked_add(num_subtables.saturating_mul(8)) else {
        return false;
    };
    if recs_end > cmap.len() {
        return false;
    }
    let Some((platform, encoding, sub)) = select_preferred_cmap_subtable(cmap, num_subtables)
    else {
        return false;
    };
    if matches!((platform, encoding), (3, 0) | (1, 0)) {
        return false;
    }
    let Some(latin_gids) = subtable_latin_gids(sub, num_glyphs) else {
        return false;
    };
    if require_mono && !flea::font_outline::all_glyphs_fixed_pitch(bytes, face_index, &latin_gids) {
        return false;
    }
    flea::font_outline::all_glyphs_have_outlines(bytes, face_index, &latin_gids[1..])
}

/// Selects the single `cmap` subtable HarfRust (`read-fonts 0.47.0` `Cmap::best_subtable`) picks
/// using only fixed-header minimum lengths, so truncated preferred subtables win and fail validation
/// without falling through to lower-priority subtables.
fn select_preferred_cmap_subtable(cmap: &[u8], num_subtables: usize) -> Option<(u16, u16, &[u8])> {
    for (want_platform, want_encoding) in HARFRUST_CMAP_ORDER {
        for i in 0..num_subtables {
            let base = 4 + i * 8;
            if be_u16(cmap, base) != Some(want_platform)
                || be_u16(cmap, base + 2) != Some(want_encoding)
            {
                continue;
            }
            let Some(sub_off) = be_u32(cmap, base + 4)
                .filter(|&o| o != 0)
                .map(|o| o as usize)
            else {
                continue;
            };
            let Some(sub) = cmap.get(sub_off..) else {
                continue;
            };
            if has_harfrust_subtable_header(sub) {
                return Some((want_platform, want_encoding, sub));
            }
        }
    }
    None
}

/// Matches `read-fonts 0.47.0` `Cmap::best_subtable` fixed-header selection minimums (`MIN_SIZE`).
fn has_harfrust_subtable_header(sub: &[u8]) -> bool {
    let Some(format) = be_u16(sub, 0) else {
        return false;
    };
    let min_len = match format {
        0 => 262,
        4 => 16,
        6 => 10,
        10 => 20,
        12 | 13 => 16,
        _ => return false,
    };
    sub.len() >= min_len
}

struct Format4Layout {
    seg_count: usize,
    end_off: usize,
    start_off: usize,
    delta_off: usize,
    range_off: usize,
    glyph_id_array_off: usize,
    glyph_id_array_words: usize,
}

fn parse_format4(sub: &[u8]) -> Option<Format4Layout> {
    let seg_x2 = usize::from(be_u16(sub, 6)?);
    if seg_x2 < 2 || !seg_x2.is_multiple_of(2) {
        return None;
    }
    let end_off = 14usize;
    let start_off = end_off.checked_add(seg_x2)?.checked_add(2)?;
    let delta_off = start_off.checked_add(seg_x2)?;
    let range_off = delta_off.checked_add(seg_x2)?;
    let glyph_id_array_off = range_off.checked_add(seg_x2)?;
    if glyph_id_array_off > sub.len() {
        return None;
    }
    Some(Format4Layout {
        seg_count: seg_x2 / 2,
        end_off,
        start_off,
        delta_off,
        range_off,
        glyph_id_array_off,
        glyph_id_array_words: (sub.len() - glyph_id_array_off) / 2,
    })
}

fn validate_format4(sub: &[u8]) -> bool {
    let Some(layout) = parse_format4(sub) else {
        return false;
    };
    let mut prev_end: Option<u16> = None;
    for i in 0..layout.seg_count {
        let Some(end) = be_u16(sub, layout.end_off + i * 2) else {
            return false;
        };
        let Some(start) = be_u16(sub, layout.start_off + i * 2) else {
            return false;
        };
        if start > end || prev_end.is_some_and(|prev| start <= prev) {
            return false;
        }
        prev_end = Some(end);
        let Some(range_offset) = be_u16(sub, layout.range_off + i * 2) else {
            return false;
        };
        if !range_offset.is_multiple_of(2) {
            return false;
        }
        if range_offset != 0 {
            let rem_segs = layout.seg_count - i;
            let half = usize::from(range_offset / 2);
            let Some(last_word) = half
                .checked_sub(rem_segs)
                .and_then(|base| base.checked_add(usize::from(end - start)))
            else {
                return false;
            };
            if last_word >= layout.glyph_id_array_words {
                return false;
            }
        }
    }
    true
}

fn validate_format12(sub: &[u8]) -> bool {
    let Some(count) = be_u32(sub, 12).map(|n| n as usize) else {
        return false;
    };
    let Some(groups_end) = count.checked_mul(12).and_then(|n| 16usize.checked_add(n)) else {
        return false;
    };
    if groups_end > sub.len() {
        return false;
    }
    let mut prev_end: Option<u32> = None;
    for i in 0..count {
        let at = 16 + i * 12;
        let Some(start) = be_u32(sub, at) else {
            return false;
        };
        let Some(end) = be_u32(sub, at + 4) else {
            return false;
        };
        if start > end || prev_end.is_some_and(|prev| start <= prev) {
            return false;
        }
        prev_end = Some(end);
    }
    true
}

/// Validates full variable-length array bounds and segment/group invariants on the selected subtable.
fn has_valid_subtable_arrays(sub: &[u8], format: u16) -> bool {
    match format {
        0 => sub.len() >= 262,
        4 => validate_format4(sub),
        6 => be_u16(sub, 8).is_some_and(|count| {
            usize::from(count)
                .checked_mul(2)
                .and_then(|n| 10usize.checked_add(n))
                .is_some_and(|end| end <= sub.len())
        }),
        12 => validate_format12(sub),
        _ => false,
    }
}

fn is_symbolic_os2(os2: &[u8]) -> bool {
    let family_class_symbolic = be_u16(os2, 30).is_some_and(|class| (class >> 8) == 12);
    let panose_pictorial = os2.get(32).copied() == Some(5);
    let symbol_codepage = be_u32(os2, 78).is_some_and(|cp1| (cp1 & 0x8000_0000) != 0);
    family_class_symbolic || panose_pictorial || symbol_codepage
}

/// Returns `[space, '0'..='9', 'A'..='Z', 'a'..='z']` glyph IDs when all 63 map to distinct non-zero IDs.
fn subtable_latin_gids(sub: &[u8], num_glyphs: usize) -> Option<[u16; LATIN_TOTAL_COUNT]> {
    let format = be_u16(sub, 0)?;
    if !has_valid_subtable_arrays(sub, format) {
        return None;
    }
    let lookup = |cp: u32| -> Option<u16> {
        let gid = match format {
            0 => lookup_format0(sub, cp)?,
            4 => lookup_format4(sub, u16::try_from(cp).ok()?)?,
            6 => lookup_format6(sub, u16::try_from(cp).ok()?)?,
            12 => lookup_format12(sub, cp)?,
            _ => return None,
        };
        (gid != 0 && usize::from(gid) < num_glyphs).then_some(gid)
    };
    let mut gids = [0u16; LATIN_TOTAL_COUNT];
    gids[0] = lookup(b' ' as u32)?;
    let mut idx = 1usize;
    for range in [b'0'..=b'9', b'A'..=b'Z', b'a'..=b'z'] {
        for ch in range {
            gids[idx] = lookup(ch as u32)?;
            idx += 1;
        }
    }
    let mut sorted = gids;
    sorted.sort_unstable();
    if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    Some(gids)
}

fn lookup_format0(sub: &[u8], cp: u32) -> Option<u16> {
    if sub.len() < 262 || cp > 255 {
        return None;
    }
    Some(u16::from(sub[6 + cp as usize]))
}

fn lookup_format6(sub: &[u8], cp: u16) -> Option<u16> {
    let first = be_u16(sub, 6)?;
    let count = be_u16(sub, 8)?;
    let rel = cp.checked_sub(first)?;
    if rel >= count {
        return None;
    }
    be_u16(sub, 10 + usize::from(rel) * 2)
}

fn lookup_format4(sub: &[u8], cp: u16) -> Option<u16> {
    let layout = parse_format4(sub)?;
    for i in 0..layout.seg_count {
        let end_code = be_u16(sub, layout.end_off + i * 2)?;
        if cp > end_code {
            continue;
        }
        let start_code = be_u16(sub, layout.start_off + i * 2)?;
        if cp < start_code {
            return None;
        }
        let id_delta = be_u16(sub, layout.delta_off + i * 2)?;
        let range_offset = be_u16(sub, layout.range_off + i * 2)?;
        let gid = if range_offset == 0 {
            cp.wrapping_add(id_delta)
        } else {
            if !range_offset.is_multiple_of(2) {
                return None;
            }
            let rem_segs = layout.seg_count - i;
            let half = usize::from(range_offset / 2);
            let word_idx = half
                .checked_sub(rem_segs)?
                .checked_add(usize::from(cp - start_code))?;
            if word_idx >= layout.glyph_id_array_words {
                return None;
            }
            let glyph_pos = layout
                .glyph_id_array_off
                .checked_add(word_idx.checked_mul(2)?)?;
            let raw = be_u16(sub, glyph_pos)?;
            if raw == 0 {
                0
            } else {
                raw.wrapping_add(id_delta)
            }
        };
        return (gid != 0).then_some(gid);
    }
    None
}

fn lookup_format12(sub: &[u8], cp: u32) -> Option<u16> {
    let num_groups = be_u32(sub, 12)? as usize;
    let groups_end = 16usize.checked_add(num_groups.checked_mul(12)?)?;
    if groups_end > sub.len() {
        return None;
    }
    let (mut lo, mut hi) = (0usize, num_groups);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let at = 16 + mid * 12;
        let start = be_u32(sub, at)?;
        let end_c = be_u32(sub, at + 4)?;
        if cp < start {
            hi = mid;
        } else if cp > end_c {
            lo = mid + 1;
        } else {
            let start_gid = be_u32(sub, at + 8)?;
            return u16::try_from(start_gid.checked_add(cp - start)?).ok();
        }
    }
    None
}
