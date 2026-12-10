// EXIF orientation parsing (JPEG APP1 and WebP EXIF chunk) and exact pixel transforms for values 1..=8.

const SEGMENT_BUDGET: usize = 64;
const CHUNK_BUDGET: usize = 64;
const APP1: u8 = 0xE1;
const EXIF_MAGIC: &[u8] = b"Exif\0\0";
const TAG_ORIENTATION: u16 = 0x0112;
const TIFF_SHORT: u16 = 3;

/// Reads EXIF orientation (1..=8) from JPEG bytes, returning 1 when absent or unreadable.
pub(crate) fn jpeg_orientation(bytes: &[u8]) -> u8 {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return 1;
    }
    let mut at = 2usize;
    for _ in 0..SEGMENT_BUDGET {
        if at >= bytes.len() || bytes[at] != 0xFF {
            break;
        }
        while at < bytes.len() && bytes[at] == 0xFF {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        let marker = bytes[at];
        at += 1;
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        let Some(len_bytes) = bytes.get(at..at + 2) else {
            break;
        };
        let seg_len = u16::from_be_bytes([len_bytes[0], len_bytes[1]]) as usize;
        if seg_len < 2 {
            break;
        }
        let body_start = at + 2;
        let Some(body_end) = body_start.checked_add(seg_len - 2) else {
            break;
        };
        let Some(body) = bytes.get(body_start..body_end) else {
            break;
        };
        if marker == APP1 {
            if let Some(tiff) = body.strip_prefix(EXIF_MAGIC) {
                if let Some(orient) = tiff_orientation(tiff) {
                    return orient;
                }
            }
        }
        at = body_end;
    }
    1
}

/// Reads EXIF orientation (1..=8) from a WebP RIFF container's EXIF chunk, returning 1 when absent.
pub(crate) fn webp_orientation(bytes: &[u8]) -> u8 {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return 1;
    }
    let mut at = 12usize;
    for _ in 0..CHUNK_BUDGET {
        let Some(head) = bytes.get(at..at + 8) else {
            break;
        };
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body_start = at + 8;
        let Some(body_end) = body_start.checked_add(size) else {
            break;
        };
        let Some(body) = bytes.get(body_start..body_end) else {
            break;
        };
        if &head[0..4] == b"EXIF" {
            let tiff = body.strip_prefix(EXIF_MAGIC).unwrap_or(body);
            if let Some(orient) = tiff_orientation(tiff) {
                return orient;
            }
        }
        let padded = size.checked_add(size & 1).unwrap_or(size);
        let Some(next) = body_start.checked_add(padded) else {
            break;
        };
        at = next;
    }
    1
}

/// Extracts IFD0 tag 0x0112 (Orientation) from a TIFF header block; returns 1..=8 when valid.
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
    if read_u16(2)? != 42 {
        return None;
    }
    let ifd0 = read_u32(4)? as usize;
    let count = usize::from(read_u16(ifd0)?).min(256);
    for i in 0..count {
        let entry = ifd0.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        let tag = read_u16(entry)?;
        if tag != TAG_ORIENTATION {
            continue;
        }
        let ty = read_u16(entry + 2)?;
        let n = read_u32(entry + 4)?;
        if ty == TIFF_SHORT && n >= 1 {
            let val = read_u16(entry + 8)?;
            if (1..=8).contains(&val) {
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
    if orient <= 1 || orient > 8 {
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
