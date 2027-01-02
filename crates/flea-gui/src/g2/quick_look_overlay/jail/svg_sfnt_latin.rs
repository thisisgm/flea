//! SFNT Latin glyph coverage, real decodable outline verification, and OS/2 symbolic classification checks.
use super::{be_u16, be_u32, table_slice, TableRec};

const MIN_HEAD_LEN: usize = 54;
const MIN_MAXP_LEN: usize = 6;
const LATIN_VISIBLE_COUNT: usize = 62;
const LATIN_TOTAL_COUNT: usize = LATIN_VISIBLE_COUNT + 1;

/// Verifies the selected face carries non-symbolic OS/2 metadata, 63 distinct non-zero Latin glyph IDs (space + alphanumerics), and decodable outlines for all 62 visible alphanumerics.
pub(super) fn verify_latin_face(bytes: &[u8], face_index: usize, records: &[TableRec]) -> bool {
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
    for i in 0..num_subtables {
        let base = 4 + i * 8;
        let Some(platform) = be_u16(cmap, base) else {
            continue;
        };
        let Some(encoding) = be_u16(cmap, base + 2) else {
            continue;
        };
        let is_unicode = (platform == 0 && encoding <= 4)
            || (platform == 3 && (encoding == 1 || encoding == 10));
        if !is_unicode {
            continue;
        }
        let Some(sub_off) = be_u32(cmap, base + 4).map(|o| o as usize) else {
            continue;
        };
        let Some(sub) = cmap.get(sub_off..) else {
            continue;
        };
        if let Some(visible_gids) = subtable_latin_gids(sub, num_glyphs)
            && flea::font_outline::all_glyphs_have_outlines(bytes, face_index, &visible_gids)
        {
            return true;
        }
    }
    false
}

fn is_symbolic_os2(os2: &[u8]) -> bool {
    let family_class_symbolic = be_u16(os2, 30).is_some_and(|class| (class >> 8) == 12);
    let panose_pictorial = os2.get(32).copied() == Some(5);
    let symbol_codepage = be_u32(os2, 78).is_some_and(|cp1| (cp1 & 0x8000_0000) != 0);
    family_class_symbolic || panose_pictorial || symbol_codepage
}

/// Returns the 62 visible alphanumeric glyph IDs when the subtable maps space + `0-9` + `A-Z` + `a-z` to 63 distinct non-zero IDs.
fn subtable_latin_gids(sub: &[u8], num_glyphs: usize) -> Option<[u16; LATIN_VISIBLE_COUNT]> {
    let format = be_u16(sub, 0)?;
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
    let space_gid = lookup(b' ' as u32)?;
    let mut visible = [0u16; LATIN_VISIBLE_COUNT];
    let mut all = [0u16; LATIN_TOTAL_COUNT];
    all[0] = space_gid;
    let mut idx = 0usize;
    for range in [b'0'..=b'9', b'A'..=b'Z', b'a'..=b'z'] {
        for ch in range {
            let gid = lookup(ch as u32)?;
            visible[idx] = gid;
            all[idx + 1] = gid;
            idx += 1;
        }
    }
    all.sort_unstable();
    if all.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    Some(visible)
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
    let seg_count_x2 = be_u16(sub, 6)? as usize;
    if seg_count_x2 < 2 || !seg_count_x2.is_multiple_of(2) {
        return None;
    }
    let seg_count = seg_count_x2 / 2;
    let end_off = 14usize;
    let start_off = end_off.checked_add(seg_count_x2)?.checked_add(2)?;
    let delta_off = start_off.checked_add(seg_count_x2)?;
    let range_off = delta_off.checked_add(seg_count_x2)?;
    if range_off.checked_add(seg_count_x2)? > sub.len() {
        return None;
    }
    for i in 0..seg_count {
        let end_code = be_u16(sub, end_off + i * 2)?;
        if cp > end_code {
            continue;
        }
        let start_code = be_u16(sub, start_off + i * 2)?;
        if cp < start_code {
            return None;
        }
        let id_delta = be_u16(sub, delta_off + i * 2)?;
        let ro_pos = range_off + i * 2;
        let id_range_offset = be_u16(sub, ro_pos)? as usize;
        let gid = if id_range_offset == 0 {
            cp.wrapping_add(id_delta)
        } else {
            let glyph_pos = ro_pos
                .checked_add(id_range_offset)?
                .checked_add(usize::from(cp - start_code).checked_mul(2)?)?;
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
