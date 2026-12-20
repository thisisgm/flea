use super::container::{sniff, Input, MAX_ART};
use std::io::{Read, Seek};

#[path = "audio_id3.rs"]
mod id3;
#[path = "audio_ogg.rs"]
mod ogg;

const MAX_METADATA_BLOCKS: usize = 16_384;
const PICTURE_OVERHEAD: usize = 64 * 1024;

pub(super) fn extract<R: Read + Seek>(input: &mut Input<R>) -> Option<Vec<u8>> {
    match input.array::<4>(0)? {
        [b'I', b'D', b'3', _] => id3::extract(input),
        [b'f', b'L', b'a', b'C'] => flac(input),
        [b'O', b'g', b'g', b'S'] => ogg::extract(input),
        _ => {
            let end = input.len;
            let mut boxes_left = MAX_METADATA_BLOCKS;
            bmff(input, 0, end, Stage::File, &mut boxes_left)
        }
    }
}

fn picture(mut bytes: Vec<u8>) -> Option<(u32, Vec<u8>)> {
    let mut rest = bytes.as_slice();
    let kind = be32(&mut rest)?;
    // The first two variable fields are MIME type and description.
    for _ in 0..2 {
        let len = be32(&mut rest)? as usize;
        rest = rest.get(len..)?;
    }
    rest = rest.get(16..)?;
    let len = be32(&mut rest)? as usize;
    if len != rest.len() || len > MAX_ART {
        return None;
    }
    sniff(rest)?;
    let start = bytes.len() - len;
    bytes.copy_within(start.., 0);
    bytes.truncate(len);
    Some((kind, bytes))
}

fn be32(rest: &mut &[u8]) -> Option<u32> {
    let (value, tail) = rest.split_first_chunk()?;
    *rest = tail;
    Some(u32::from_be_bytes(*value))
}

fn flac<R: Read + Seek>(input: &mut Input<R>) -> Option<Vec<u8>> {
    let mut at = 4;
    let mut first = None;
    for _ in 0..MAX_METADATA_BLOCKS {
        let [kind, a, b, c] = input.array(at)?;
        let len = u32::from_be_bytes([0, a, b, c]) as usize;
        let body = at + 4;
        at = body + len as u64;
        if at > input.len {
            return None;
        }
        if kind & 127 == 6
            && let Some((kind, art)) = input.bytes(body, len, MAX_ART + PICTURE_OVERHEAD).and_then(picture)
        {
            if kind == 3 {
                return Some(art);
            }
            first.get_or_insert(art);
        }
        if kind & 128 != 0 {
            return first;
        }
    }
    None
}

#[derive(Clone, Copy)]
enum Stage {
    File,
    Moov,
    Udta,
    Meta,
    Ilst,
    Cover,
}

fn bmff<R: Read + Seek>(
    input: &mut Input<R>,
    mut at: u64,
    end: u64,
    stage: Stage,
    boxes_left: &mut usize,
) -> Option<Vec<u8>> {
    while end.checked_sub(at)? >= 8 && *boxes_left > 0 {
        *boxes_left -= 1;
        let [a, b, c, d, w, x, y, z] = input.array(at)?;
        let (len, head) = match u32::from_be_bytes([a, b, c, d]) {
            0 => (end - at, 8),
            1 if end - at >= 16 => (u64::from_be_bytes(input.array(at + 8)?), 16),
            1 => return None,
            n => (u64::from(n), 8),
        };
        if len < head || len > end - at {
            return None;
        }
        let body = at + head;
        at += len;
        let next = match (stage, &[w, x, y, z]) {
            (Stage::File, b"moov") => Some((Stage::Moov, 0)),
            (Stage::Moov, b"udta") => Some((Stage::Udta, 0)),
            (Stage::Moov | Stage::Udta, b"meta") => Some((Stage::Meta, 4)),
            (Stage::Meta, b"ilst") => Some((Stage::Ilst, 0)),
            (Stage::Ilst, b"covr") => Some((Stage::Cover, 0)),
            (Stage::Cover, b"data") if at - body > 8 => {
                let size = usize::try_from(at - body - 8).ok()?;
                if let Some(art) = input.bytes(body + 8, size, MAX_ART).filter(|bytes| sniff(bytes).is_some()) {
                    return Some(art);
                }
                None
            }
            _ => None,
        };
        if let Some((stage, skip)) = next
            && at - body >= skip
            && let Some(art) = bmff(input, body + skip, at, stage, boxes_left)
        {
            return Some(art);
        }
    }
    None
}

#[cfg(test)]
#[path = "audio_art_tests.rs"]
mod tests;
