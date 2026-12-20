// Container metadata scanners (ICC profiles, EXIF orientation) and exact pixel transforms for orientations 1..=8.
use super::pngio::PNG_SIG;

pub(crate) const JPEG_SOI: [u8; 2] = [0xFF, 0xD8];
pub(crate) const RIFF_MAGIC: &[u8; 4] = b"RIFF";
pub(crate) const WEBP_MAGIC: &[u8; 4] = b"WEBP";
pub(crate) const WEBP_HEADER_BYTES: usize = 12;

const SEGMENT_BUDGET: usize = 64;
const WEBP_CHUNK_BUDGET: usize = 64;
const PNG_CHUNK_BUDGET: usize = 8192;

const JPEG_MARKER_PREFIX: u8 = 0xFF;
const JPEG_TEM: u8 = 0x01;
const JPEG_RST_FIRST: u8 = 0xD0;
const JPEG_SOI_MARKER: u8 = 0xD8;
const JPEG_EOI: u8 = 0xD9;
const JPEG_SOS: u8 = 0xDA;
const JPEG_APP1: u8 = 0xE1;
const JPEG_APP2: u8 = 0xE2;
const JPEG_MIN_SEG_LEN: usize = 2;

const EXIF_MAGIC: &[u8] = b"Exif\0\0";
const ICC_PROFILE_MAGIC: &[u8] = b"ICC_PROFILE\0";

const PNG_CHUNK_HEADER_BYTES: usize = 8;
const PNG_CHUNK_OVERHEAD: usize = 12;
const PNG_CHUNK_ICCP: &[u8; 4] = b"iCCP";
const PNG_CHUNK_EXIF: &[u8; 4] = b"eXIf";
const PNG_CHUNK_IEND: &[u8; 4] = b"IEND";

const RIFF_CHUNK_HEADER_BYTES: usize = 8;
const WEBP_CHUNK_VP8X: &[u8; 4] = b"VP8X";
const WEBP_CHUNK_ICCP: &[u8; 4] = b"ICCP";
const WEBP_CHUNK_EXIF: &[u8; 4] = b"EXIF";
const VP8X_FLAG_ICCP: u8 = 0x20;
const VP8X_FLAG_EXIF: u8 = 0x08;

const TIFF_MAGIC: u16 = 42;
const TIFF_MAGIC_OFF: usize = 2;
const TIFF_IFD0_OFF: usize = 4;
const MAX_IFD_ENTRIES: usize = 256;
const IFD_COUNT_BYTES: usize = 2;
const IFD_ENTRY_BYTES: usize = 12;
const IFD_TYPE_OFF: usize = 2;
const IFD_COUNT_OFF: usize = 4;
const IFD_VALUE_OFF: usize = 8;
const TAG_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;
const ORIENT_DEFAULT: u8 = 1;
const ORIENT_MIN: u16 = 1;
const ORIENT_MAX: u16 = 8;

// Sample input: JPEG starting with FF D8, APP1 "Exif\0\0" + TIFF IFD0, optional APP2 "ICC_PROFILE\0", ending at SOS FF DA; returns None to fall back on ICC profiles or malformed headers.
pub(crate) fn jpeg_metadata(bytes: &[u8]) -> Option<u8> {
    jpeg_orientation(bytes, false)
}

pub(super) fn jpeg_orientation(bytes: &[u8], embedded: bool) -> Option<u8> {
    if bytes.len() < 4 || !bytes.starts_with(&JPEG_SOI) {
        return None;
    }
    let mut orient = ORIENT_DEFAULT;
    let mut found_orient = false;
    let mut at = JPEG_SOI.len();
    for _ in 0..SEGMENT_BUDGET {
        if at >= bytes.len() || bytes[at] != JPEG_MARKER_PREFIX {
            return None;
        }
        while at < bytes.len() && bytes[at] == JPEG_MARKER_PREFIX {
            at += 1;
        }
        if at >= bytes.len() {
            return None;
        }
        let marker = bytes[at];
        at += 1;
        if marker == JPEG_SOS || marker == JPEG_EOI {
            return Some(orient);
        }
        if marker == JPEG_TEM || (JPEG_RST_FIRST..=JPEG_SOI_MARKER).contains(&marker) {
            continue;
        }
        let len_bytes = bytes.get(at..at + JPEG_MIN_SEG_LEN)?;
        let seg_len = u16::from_be_bytes([len_bytes[0], len_bytes[1]]) as usize;
        if seg_len < JPEG_MIN_SEG_LEN {
            return None;
        }
        let body_start = at + JPEG_MIN_SEG_LEN;
        let body_end = body_start.checked_add(seg_len - JPEG_MIN_SEG_LEN)?;
        let body = bytes.get(body_start..body_end)?;
        if !embedded && marker == JPEG_APP2 && body.starts_with(ICC_PROFILE_MAGIC) {
            return None;
        }
        if marker == JPEG_APP1 && !found_orient
            && let Some(tiff) = body.strip_prefix(EXIF_MAGIC)
                && let Some(val) = tiff_orientation(tiff) {
                    orient = val;
                    found_orient = true;
                }
        at = body_end;
    }
    None
}

// Sample input: PNG 8-byte signature followed by [be32 len][4-byte type][data][be32 crc] chunks through IEND; returns true when iCCP, eXIf, or malformed structure requires fallback.
pub(crate) fn png_needs_fallback(bytes: &[u8]) -> bool {
    png_orientation(bytes, false).is_none()
}

pub(super) fn png_orientation(bytes: &[u8], embedded: bool) -> Option<u8> {
    if !bytes.starts_with(&PNG_SIG) {
        return None;
    }
    let mut at = PNG_SIG.len();
    for _ in 0..PNG_CHUNK_BUDGET {
        let head = bytes.get(at..at + PNG_CHUNK_HEADER_BYTES)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let chunk_type = &head[4..8];
        let next = at.checked_add(PNG_CHUNK_OVERHEAD)?.checked_add(len)?;
        if next > bytes.len() {
            return None;
        }
        if !embedded && (chunk_type == PNG_CHUNK_ICCP || chunk_type == PNG_CHUNK_EXIF) {
            return None;
        }
        if chunk_type == PNG_CHUNK_EXIF
            && let Some(orient) = tiff_orientation(&bytes[at + PNG_CHUNK_HEADER_BYTES..next - 4])
        {
            return Some(orient);
        }
        if chunk_type == PNG_CHUNK_IEND {
            return Some(ORIENT_DEFAULT);
        }
        at = next;
    }
    None
}

// Sample input: RIFF [le32 size] WEBP followed by [4-byte tag][le32 len][data + pad] chunks; returns true when ICCP, EXIF, VP8X color/orientation flags, or malformed chunks require fallback.
pub(crate) fn webp_needs_fallback(bytes: &[u8]) -> bool {
    webp_orientation(bytes, false).is_none()
}

pub(super) fn webp_orientation(bytes: &[u8], embedded: bool) -> Option<u8> {
    if bytes.len() < WEBP_HEADER_BYTES || &bytes[0..4] != RIFF_MAGIC || &bytes[8..12] != WEBP_MAGIC
    {
        return None;
    }
    let mut at = WEBP_HEADER_BYTES;
    for _ in 0..WEBP_CHUNK_BUDGET {
        if at == bytes.len() {
            return Some(ORIENT_DEFAULT);
        }
        let head = bytes.get(at..at + RIFF_CHUNK_HEADER_BYTES)?;
        let tag = &head[0..4];
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body_start = at + RIFF_CHUNK_HEADER_BYTES;
        let body_end = body_start.checked_add(size)?;
        let body = bytes.get(body_start..body_end)?;
        if !embedded && (tag == WEBP_CHUNK_ICCP || tag == WEBP_CHUNK_EXIF
            || (tag == WEBP_CHUNK_VP8X && body.first().is_some_and(|&flags| {
                (flags & (VP8X_FLAG_ICCP | VP8X_FLAG_EXIF)) != 0
            })))
        {
            return None;
        }
        if tag == WEBP_CHUNK_EXIF
            && let Some(orient) = tiff_orientation(body.strip_prefix(EXIF_MAGIC).unwrap_or(body))
        {
            return Some(orient);
        }
        let padded = size.checked_add(size & 1).unwrap_or(size);
        let next = body_start.checked_add(padded)?;
        if body_end == bytes.len() || next >= bytes.len() {
            return Some(ORIENT_DEFAULT);
        }
        at = next;
    }
    None
}

// Sample input: TIFF header "II"/42 (LE) or "MM"/42 (BE), u32 IFD0 offset, u16 entry count, 12-byte entries containing tag 0x0112 (type SHORT, count 1, inline value 1..=8).
pub(crate) fn tiff_orientation(tiff: &[u8]) -> Option<u8> {
    let little = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let read_u16 = |off: usize| -> Option<u16> {
        let s = tiff.get(off..off.checked_add(2)?)?;
        Some(if little {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let s = tiff.get(off..off.checked_add(4)?)?;
        Some(if little {
            u32::from_le_bytes([s[0], s[1], s[2], s[3]])
        } else {
            u32::from_be_bytes([s[0], s[1], s[2], s[3]])
        })
    };
    if read_u16(TIFF_MAGIC_OFF)? != TIFF_MAGIC {
        return None;
    }
    let ifd0 = read_u32(TIFF_IFD0_OFF)? as usize;
    let count = usize::from(read_u16(ifd0)?).min(MAX_IFD_ENTRIES);
    for i in 0..count {
        let entry = ifd0
            .checked_add(IFD_COUNT_BYTES)?
            .checked_add(i.checked_mul(IFD_ENTRY_BYTES)?)?;
        let tag = read_u16(entry)?;
        if tag != TAG_ORIENTATION {
            continue;
        }
        let ty = read_u16(entry + IFD_TYPE_OFF)?;
        let n = read_u32(entry + IFD_COUNT_OFF)?;
        if ty == TIFF_SHORT && n == 1 {
            let val = read_u16(entry + IFD_VALUE_OFF)?;
            if (ORIENT_MIN..=ORIENT_MAX).contains(&val) {
                return Some(val as u8);
            }
        }
        return None;
    }
    None
}

/// Applies EXIF orientation 1..=8 to tightly packed RGB or RGBA pixel buffers.
pub(crate) fn apply_orientation(
    pixels: Vec<u8>,
    w: u32,
    h: u32,
    channels: usize,
    orient: u8,
) -> Option<(Vec<u8>, u32, u32)> {
    if orient <= ORIENT_DEFAULT || orient > ORIENT_MAX as u8 {
        return Some((pixels, w, h));
    }
    let (wu, hu) = (w as usize, h as usize);
    let len = wu.checked_mul(hu)?.checked_mul(channels)?;
    if pixels.len() < len {
        return None;
    }
    let (ow, oh) = if orient >= 5 { (h, w) } else { (w, h) };
    let (owu, ohu) = (ow as usize, oh as usize);
    let mut out = vec![0u8; len];
    for dy in 0..ohu {
        for dx in 0..owu {
            let (sx, sy) = match orient {
                2 => (wu - 1 - dx, dy),
                3 => (wu - 1 - dx, hu - 1 - dy),
                4 => (dx, hu - 1 - dy),
                5 => (dy, dx),
                6 => (dy, hu - 1 - dx),
                7 => (wu - 1 - dy, hu - 1 - dx),
                8 => (wu - 1 - dy, dx),
                _ => (dx, dy),
            };
            let src_at = (sy * wu + sx) * channels;
            let dst_at = (dy * owu + dx) * channels;
            out[dst_at..dst_at + channels].copy_from_slice(&pixels[src_at..src_at + channels]);
        }
    }
    Some((out, ow, oh))
}
