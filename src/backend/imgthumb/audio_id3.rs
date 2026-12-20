use super::{sniff, Input, MAX_ART, MAX_METADATA_BLOCKS, PICTURE_OVERHEAD};
use std::io::{Cursor, Read, Seek};

const MAX_TAG_WITH_UNSYNC: usize = 2 * MAX_ART + PICTURE_OVERHEAD;

fn synchsafe(bytes: [u8; 4]) -> Option<u32> {
    bytes.into_iter().try_fold(0, |n, b| (b < 128).then_some((n << 7) | u32::from(b)))
}

fn unsync(bytes: &mut Vec<u8>) {
    let mut written = 0;
    let mut previous = 0;
    for read in 0..bytes.len() {
        let byte = bytes[read];
        if previous != 0xff || byte != 0 {
            bytes[written] = byte;
            written += 1;
        }
        previous = byte;
    }
    bytes.truncate(written);
}

pub(super) fn extract<R: Read + Seek>(input: &mut Input<R>) -> Option<Vec<u8>> {
    let [_, _, _, version, revision, flags, a, b, c, d] = input.array(0)?;
    if !matches!(version, 2..=4) || revision == 255 || (version == 2 && flags & 0x40 != 0) {
        return None;
    }
    let size = synchsafe([a, b, c, d])? as usize;
    let end = 10 + size as u64;
    if end > input.len {
        return None;
    }
    if version < 4 && flags & 0x80 != 0 {
        // In v2.2/v2.3 the frame sizes count the bytes before tag-wide unsynchronisation.
        let mut tag = input.bytes(10, size, MAX_TAG_WITH_UNSYNC)?;
        unsync(&mut tag);
        let mut input = Input::new(Cursor::new(tag)).ok()?;
        let end = input.len;
        return frames(&mut input, 0, end, version, flags & !0x80);
    }
    frames(input, 10, end, version, flags)
}

fn frames<R: Read + Seek>(
    input: &mut Input<R>,
    mut at: u64,
    end: u64,
    version: u8,
    flags: u8,
) -> Option<Vec<u8>> {
    if version >= 3 && flags & 0x40 != 0 {
        if end - at < 4 {
            return None;
        }
        let size = input.array(at)?;
        let size = if version == 4 {
            u64::from(synchsafe(size)?)
        } else {
            u64::from(u32::from_be_bytes(size)) + 4
        };
        if size < 6 || size > end - at {
            return None;
        }
        at += size;
    }
    let mut first = None;
    for _ in 0..MAX_METADATA_BLOCKS {
        let (head, size, is_picture, frame_flags) = if version == 2 {
            if end - at < 6 {
                break;
            }
            let [a, b, c, x, y, z] = input.array(at)?;
            (6, u32::from_be_bytes([0, x, y, z]), [a, b, c] == *b"PIC", 0)
        } else {
            if end - at < 10 {
                break;
            }
            let [a, b, c, d, w, x, y, z, _, frame_flags] = input.array(at)?;
            let size = if version == 4 { synchsafe([w, x, y, z])? } else { u32::from_be_bytes([w, x, y, z]) };
            (10, size, [a, b, c, d] == *b"APIC", frame_flags)
        };
        let body = at + head;
        if size == 0 || u64::from(size) > end - body {
            break;
        }
        at = body + u64::from(size);
        let unsupported = (version == 3 && frame_flags & 0xc0 != 0)
            || (version == 4 && frame_flags & 0x0c != 0);
        if !is_picture || unsupported {
            continue;
        }
        let encoded = version == 4 && (flags & 0x80 != 0 || frame_flags & 2 != 0);
        let cap = if encoded { MAX_TAG_WITH_UNSYNC } else { MAX_ART + PICTURE_OVERHEAD };
        let Some(mut bytes) = input.bytes(body, size as usize, cap) else {
            continue;
        };
        if encoded {
            unsync(&mut bytes);
        }
        let group = (version == 3 && frame_flags & 0x20 != 0)
            || (version == 4 && frame_flags & 0x40 != 0);
        let prefix = usize::from(group) + if version == 4 && frame_flags & 1 != 0 { 4 } else { 0 };
        let Some((kind, start)) = bytes.get(prefix..).and_then(|data| picture(data, version)) else {
            continue;
        };
        bytes.copy_within(prefix + start.., 0);
        bytes.truncate(bytes.len() - prefix - start);
        if kind == 3 {
            return Some(bytes);
        }
        first.get_or_insert(bytes);
    }
    first
}

fn picture(bytes: &[u8], version: u8) -> Option<(u8, usize)> {
    let (&encoding, rest) = bytes.split_first()?;
    let format = if version == 2 { 3 } else { rest.iter().position(|&b| b == 0)? + 1 };
    let (&kind, desc) = rest.get(format..)?.split_first()?;
    let end = match encoding {
        0 | 3 => desc.iter().position(|&b| b == 0)? + 1,
        1 | 2 => (desc.as_chunks::<2>().0.iter().position(|pair| *pair == [0, 0])? + 1) * 2,
        _ => return None,
    };
    let art = &desc[end..];
    (art.len() <= MAX_ART && sniff(art).is_some()).then_some((kind, bytes.len() - art.len()))
}
