//! In-memory SFNT/TTC directory validator and `name` table rewriter.
#[path = "svg_sfnt_latin.rs"]
mod latin;

pub(super) const MAX_REWRITTEN_FONT_BYTES: usize = 32 * 1024 * 1024;
const MAX_SFNT_TABLES: usize = 128;

#[derive(Clone, Copy)]
pub(super) struct TableRec {
    pub(super) tag: [u8; 4],
    pub(super) offset: usize,
    pub(super) length: usize,
}

/// Extracts the TTC face index from Fontconfig's packed `FC_INDEX` (low 16 bits; upper 16 bits are variable-font named instance).
pub(super) const fn ttc_face_index(fc_index: u32) -> u32 {
    fc_index & 0xFFFF
}

/// Validates Latin coverage on the selected SFNT/TTC face and rewrites its `name` table in memory under `family`.
pub(super) fn alias_family(
    bytes: &[u8],
    fc_index: u32,
    family: &str,
    postscript: &str,
) -> Option<Vec<u8>> {
    alias_family_checked(bytes, fc_index, false, family, postscript)
}

/// Validates Latin coverage (and fixed-pitch advances when `require_mono` is set) and rewrites `name` in memory.
pub(super) fn alias_family_checked(
    bytes: &[u8],
    fc_index: u32,
    require_mono: bool,
    family: &str,
    postscript: &str,
) -> Option<Vec<u8>> {
    alias_family_with_budget(
        bytes,
        fc_index,
        require_mono,
        family,
        postscript,
        MAX_REWRITTEN_FONT_BYTES,
    )
}

/// Same as `alias_family_checked`, enforcing a caller-specified rewritten output byte ceiling before any output allocation.
pub(super) fn alias_family_with_budget(
    bytes: &[u8],
    fc_index: u32,
    require_mono: bool,
    family: &str,
    postscript: &str,
    max_output_bytes: usize,
) -> Option<Vec<u8>> {
    let sfnt_offset = resolve_sfnt_offset(bytes, fc_index)?;
    let header = bytes.get(sfnt_offset..sfnt_offset.checked_add(12)?)?;
    let sfnt_version: [u8; 4] = header[0..4].try_into().ok()?;
    if !matches!(&sfnt_version, [0, 1, 0, 0] | b"OTTO" | b"true") {
        return None;
    }
    let num_tables = be_u16(header, 4)? as usize;
    if num_tables == 0 || num_tables > MAX_SFNT_TABLES {
        return None;
    }
    let dir_start = sfnt_offset.checked_add(12)?;
    let dir_end = dir_start.checked_add(num_tables.checked_mul(16)?)?;
    if dir_end > bytes.len() {
        return None;
    }

    // Validate the complete selected table directory before cloning, checksumming, or allocating output.
    let mut records = Vec::with_capacity(num_tables);
    let mut spans: Vec<(usize, usize)> = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let rec = &bytes[dir_start + i * 16..dir_start + (i + 1) * 16];
        let tag: [u8; 4] = rec[0..4].try_into().ok()?;
        let offset = be_u32(rec, 8)? as usize;
        let length = be_u32(rec, 12)? as usize;
        let end = offset.checked_add(length)?;
        if end > bytes.len() {
            return None;
        }
        if records
            .iter()
            .any(|existing: &TableRec| existing.tag == tag)
        {
            return None;
        }
        if length > 0 {
            spans.push((offset, end));
        }
        records.push(TableRec {
            tag,
            offset,
            length,
        });
    }
    spans.sort_unstable_by_key(|&(start, _)| start);
    if spans.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return None;
    }

    let face_index = ttc_face_index(fc_index) as usize;
    if !latin::verify_latin_face(bytes, face_index, &records, require_mono) {
        return None;
    }

    let name_table = build_name_table(family, postscript);
    type TableSpan = ([u8; 4], Option<(usize, usize)>);
    let mut kept: Vec<TableSpan> = Vec::with_capacity(records.len() + 1);
    for rec in &records {
        if &rec.tag != b"name" {
            kept.push((rec.tag, Some((rec.offset, rec.length))));
        }
    }
    kept.push((*b"name", None));
    kept.sort_unstable_by_key(|(tag, _)| *tag);

    let count = u16::try_from(kept.len()).ok()?;
    let out_dir_end = 12usize.checked_add(kept.len().checked_mul(16)?)?;
    let mut total_out = out_dir_end;
    for (_, span) in &kept {
        let len = span.map_or(name_table.len(), |(_, l)| l);
        total_out = total_out.checked_add(padded_len(len)?)?;
        if total_out > max_output_bytes {
            return None;
        }
    }
    let _ = u32::try_from(total_out).ok()?;

    let entry_selector = (u16::BITS - 1 - count.leading_zeros()) as u16;
    let search_range = (1u16 << entry_selector) * 16;
    let range_shift = count * 16 - search_range;

    let mut out = Vec::with_capacity(total_out);
    out.extend_from_slice(&sfnt_version);
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());
    out.resize(out_dir_end, 0);

    let mut head_offset = None;
    for (i, &(tag, span)) in kept.iter().enumerate() {
        let offset = out.len();
        let data = match span {
            Some((src_off, src_len)) => &bytes[src_off..src_off + src_len],
            None => name_table.as_slice(),
        };
        let len = data.len();
        out.extend_from_slice(data);
        if &tag == b"head" {
            head_offset = Some(offset);
            out[offset + 8..offset + 12].fill(0);
        }
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        let checksum = sfnt_checksum(&out[offset..offset + len]);
        let rec = &mut out[12 + i * 16..12 + (i + 1) * 16];
        rec[0..4].copy_from_slice(&tag);
        rec[4..8].copy_from_slice(&checksum.to_be_bytes());
        rec[8..12].copy_from_slice(&(u32::try_from(offset).ok()?).to_be_bytes());
        rec[12..16].copy_from_slice(&(u32::try_from(len).ok()?).to_be_bytes());
    }
    if let Some(head_at) = head_offset {
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(sfnt_checksum(&out));
        out[head_at + 8..head_at + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    Some(out)
}

fn resolve_sfnt_offset(bytes: &[u8], fc_index: u32) -> Option<usize> {
    let face = ttc_face_index(fc_index) as usize;
    if bytes.get(..4) == Some(b"ttcf") {
        let count = be_u32(bytes, 8)? as usize;
        if count == 0 {
            return None;
        }
        let table_end = 12usize.checked_add(count.checked_mul(4)?)?;
        if table_end > bytes.len() || face >= count {
            return None;
        }
        Some(be_u32(bytes, 12 + face * 4)? as usize)
    } else if face == 0 {
        Some(0)
    } else {
        None
    }
}

pub(super) fn table_slice<'a>(
    bytes: &'a [u8],
    records: &[TableRec],
    tag: &[u8; 4],
) -> Option<&'a [u8]> {
    records
        .iter()
        .find(|rec| &rec.tag == tag)
        .map(|rec| &bytes[rec.offset..rec.offset + rec.length])
}

fn build_name_table(family: &str, postscript: &str) -> Vec<u8> {
    let entries: [(u16, &str); 4] = [(1, family), (2, "Regular"), (4, family), (6, postscript)];
    let header_len = 6 + entries.len() * 12;
    let mut out = Vec::with_capacity(header_len + 128);
    let mut strings = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    out.extend_from_slice(&(header_len as u16).to_be_bytes());
    for (name_id, text) in entries {
        let start = strings.len() as u16;
        for unit in text.encode_utf16() {
            strings.extend_from_slice(&unit.to_be_bytes());
        }
        let len = (strings.len() as u16) - start;
        out.extend_from_slice(&3u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&0x0409u16.to_be_bytes());
        out.extend_from_slice(&name_id.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&start.to_be_bytes());
    }
    out.extend_from_slice(&strings);
    out
}

fn padded_len(len: usize) -> Option<usize> {
    len.checked_add(3).map(|n| n & !3)
}

pub(super) fn be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(super) fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let (chunks, rem) = data.as_chunks::<4>();
    for chunk in chunks {
        sum = sum.wrapping_add(u32::from_be_bytes(*chunk));
    }
    if !rem.is_empty() {
        let mut pad = [0u8; 4];
        pad[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(pad));
    }
    sum
}
