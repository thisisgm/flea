// Bounded ISO BMFF header and top-level image count probes for HEIF and AVIF containers.
use super::at;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

const BMFF_META: u64 = 1024 * 1024;
const BMFF_BOXES: usize = 64;
const HEIF_ITEMS: usize = 4096;

// Sample input: size(4) "ftyp" major(4) minor(4) compatible brands(4 each), such as "avif" "mif1" "miaf".
fn ftyp_has_brand(head: &[u8], matched: impl Fn(&[u8]) -> bool) -> bool {
    let size = head
        .get(0..4)
        .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    matched(head.get(8..12).unwrap_or(&[]))
        || head
            .get(16..size.min(head.len()))
            .unwrap_or(&[])
            .as_chunks::<4>()
            .0
            .iter()
            .any(|brand| matched(brand))
}

pub(super) fn heif_brand(head: &[u8]) -> bool {
    ftyp_has_brand(head, |brand| {
        matches!(
            brand,
            b"avif"
                | b"avis"
                | b"heic"
                | b"heix"
                | b"hevc"
                | b"hevx"
                | b"heim"
                | b"heis"
                | b"hevm"
                | b"hevs"
                | b"mif1"
                | b"msf1"
        )
    })
}

pub(super) fn heif_sequence(head: &[u8]) -> bool {
    ftyp_has_brand(head, |brand| {
        matches!(
            brand,
            b"avis" | b"hevc" | b"hevx" | b"hevm" | b"hevs" | b"msf1"
        )
    })
}

// Sample input: size(4) type(4) [largesize(8)] body; answers type, body and trailing bytes.
fn next_box(rest: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let size = u32::from_be_bytes(rest.get(0..4)?.try_into().ok()?) as usize;
    let kind = rest.get(4..8)?;
    let (start, end) = match size {
        0 => (8, rest.len()),
        1 => (
            16,
            usize::try_from(u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?)).ok()?,
        ),
        n => (8, n),
    };
    let inner = rest.get(start..end)?;
    Some((kind, inner, &rest[end..]))
}

fn boxes(body: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = body;
    std::iter::from_fn(move || {
        let (kind, inner, tail) = next_box(rest)?;
        rest = tail;
        Some((kind, inner))
    })
}

fn child<'a>(body: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    boxes(body).find(|(k, _)| *k == kind).map(|(_, b)| b)
}

fn read_be_id(bytes: &[u8], offset: usize, len: usize) -> Option<u32> {
    match len {
        2 => Some(u32::from(u16::from_be_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        ))),
        4 => Some(u32::from_be_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        )),
        _ => None,
    }
}

// ISO/IEC 14496-12 iref: from_item_ID of thmb/auxl/cdsc is a thumbnail, auxiliary image or metadata item.
fn parse_iref(body: &[u8], excluded: &mut HashSet<u32>) -> bool {
    let Some(&version) = body.first() else {
        return false;
    };
    let id_len = match version {
        0 => 2usize,
        1 => 4usize,
        _ => return false,
    };
    let Some(mut rest) = body.get(4..) else {
        return false;
    };
    let mut refs = 0usize;
    while !rest.is_empty() {
        let Some((kind, inner, tail)) = next_box(rest) else {
            return false;
        };
        rest = tail;
        refs += 1;
        if refs > HEIF_ITEMS {
            return false;
        }
        let Some(from) = read_be_id(inner, 0, id_len) else {
            return false;
        };
        let Some(count_bytes) = inner.get(id_len..id_len + 2) else {
            return false;
        };
        let count = usize::from(u16::from_be_bytes([count_bytes[0], count_bytes[1]]));
        let needed = id_len
            .checked_add(2)
            .and_then(|n| n.checked_add(count.checked_mul(id_len)?));
        if needed != Some(inner.len()) {
            return false;
        }
        if count > 0 && matches!(kind, b"thmb" | b"auxl" | b"cdsc") {
            excluded.insert(from);
        }
    }
    true
}

// Returns true only when meta proves there is exactly one top-level image item matching primary.
fn single_top_level_image(inner: &[u8], primary: u32) -> bool {
    let mut iinf: Option<&[u8]> = None;
    let mut excluded = HashSet::new();
    for (kind, body) in boxes(inner) {
        if kind == b"iinf" {
            if iinf.is_some() {
                return false;
            }
            iinf = Some(body);
        } else if kind == b"iref" && !parse_iref(body, &mut excluded) {
            return false;
        }
    }
    let Some(iinf) = iinf else {
        return false;
    };
    let Some(&version) = iinf.first() else {
        return false;
    };
    let (entry_count, mut rest) = match version {
        0 => {
            let Some(count) = read_be_id(iinf, 4, 2) else {
                return false;
            };
            let Some(tail) = iinf.get(6..) else {
                return false;
            };
            (count as usize, tail)
        }
        1 => {
            let Some(count) = read_be_id(iinf, 4, 4) else {
                return false;
            };
            let Some(tail) = iinf.get(8..) else {
                return false;
            };
            (count as usize, tail)
        }
        _ => return false,
    };
    if entry_count > HEIF_ITEMS {
        return false;
    }
    let mut top_level = 0usize;
    let mut single_id = None;
    for _ in 0..entry_count {
        let Some((kind, infe, tail)) = next_box(rest) else {
            return false;
        };
        rest = tail;
        if kind != b"infe" {
            return false;
        }
        let (Some(&ver), Some(&flags_lo)) = (infe.first(), infe.get(3)) else {
            return false;
        };
        let (item_id, item_type) = match ver {
            2 => (read_be_id(infe, 4, 2), infe.get(8..12)),
            3 => (read_be_id(infe, 4, 4), infe.get(10..14)),
            _ => return false,
        };
        let (Some(item_id), Some(item_type)) = (item_id, item_type) else {
            return false;
        };
        let hidden = flags_lo & 1 != 0;
        if hidden || excluded.contains(&item_id) || matches!(item_type, b"Exif" | b"mime" | b"uri ")
        {
            continue;
        }
        top_level += 1;
        if top_level > 1 {
            return false;
        }
        single_id = Some(item_id);
    }
    rest.is_empty() && top_level == 1 && single_id == Some(primary)
}

// Sample input: ftyp | meta(full) { pitm item | iprp { ipco { ispe w h, irot } ipma item -> property indices } }.
// libheif applies irot while decoding, so a quarter turn swaps the sides and leaves orientation 1.
pub(super) fn avif(file: &mut (impl Read + Seek)) -> Option<(u32, u32, u8, bool)> {
    let mut offset = 0u64;
    let mut meta = None;
    for _ in 0..BMFF_BOXES {
        let Some(top) = at::<8>(file, offset) else {
            break;
        };
        let raw_size = u32::from_be_bytes([top[0], top[1], top[2], top[3]]);
        let size = match raw_size {
            1 => u64::from_be_bytes(at::<8>(file, offset.checked_add(8)?)?),
            n => u64::from(n),
        };
        let min_size = if raw_size == 1 { 16 } else { 8 };
        if &top[4..8] == b"meta" {
            if !(12..=BMFF_META).contains(&size) || size < min_size {
                return None;
            }
            let header_len = min_size as usize;
            let mut body = vec![0u8; size as usize - header_len];
            file.seek(SeekFrom::Start(offset.checked_add(min_size)?))
                .ok()?;
            file.read_exact(&mut body).ok()?;
            meta = Some(body);
            break;
        }
        if size < min_size {
            return None;
        }
        offset = offset.checked_add(size)?;
    }
    let meta = meta?;
    let inner = meta.get(4..)?;
    let pitm = child(inner, b"pitm")?;
    let primary = if pitm.first()? == &0 {
        u32::from(u16::from_be_bytes(pitm.get(4..6)?.try_into().ok()?))
    } else {
        u32::from_be_bytes(pitm.get(4..8)?.try_into().ok()?)
    };
    let iprp = child(inner, b"iprp")?;
    let props: Vec<(&[u8], &[u8])> = boxes(child(iprp, b"ipco")?).collect();
    let ipma = child(iprp, b"ipma")?;
    let (version, flags) = (*ipma.first()?, *ipma.get(3)?);
    let mut pos = 4;
    let take = |pos: &mut usize, n: usize| -> Option<u32> {
        let b = ipma.get(*pos..*pos + n)?;
        *pos += n;
        Some(b.iter().fold(0u32, |acc, &v| acc << 8 | u32::from(v)))
    };
    let entries = take(&mut pos, 4)?;
    let (mut size, mut quarter) = (None, false);
    for _ in 0..entries {
        let item = take(&mut pos, if version < 1 { 2 } else { 4 })?;
        let links = take(&mut pos, 1)?;
        for _ in 0..links {
            let index = if flags & 1 == 1 {
                take(&mut pos, 2)? & 0x7fff
            } else {
                take(&mut pos, 1)? & 0x7f
            };
            if item != primary || index == 0 {
                continue;
            }
            let (kind, body) = *props.get(index as usize - 1)?;
            if kind == b"ispe" {
                let w = u32::from_be_bytes(body.get(4..8)?.try_into().ok()?);
                let h = u32::from_be_bytes(body.get(8..12)?.try_into().ok()?);
                size = Some((w, h));
            } else if kind == b"irot" {
                quarter = body.first()? & 1 == 1;
            }
        }
    }
    let (w, h) = size?;
    let single_image = single_top_level_image(inner, primary);
    Some(if quarter {
        (h, w, 1, single_image)
    } else {
        (w, h, 1, single_image)
    })
}
