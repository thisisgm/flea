use super::{picture, Input};
use crate::backend::model3d::codecs::base64_bounded;
use std::io::{Read, Seek};

const MAX_HEADER: usize = 1024 * 1024;

pub(super) fn extract<R: Read + Seek>(input: &mut Input<R>) -> Option<Vec<u8>> {
    let limit = input.len.min(MAX_HEADER as u64);
    let mut at = 0;
    let mut serial = None;
    let mut packet = Vec::new();
    let mut identification = true;
    while limit - at >= 27 {
        let head = input.array::<27>(at)?;
        if &head[..5] != b"OggS\0" {
            return None;
        }
        let stream = &head[14..18];
        let same_stream = serial
            .get_or_insert([stream[0], stream[1], stream[2], stream[3]])
            .as_slice() == stream;
        let count = usize::from(head[26]);
        let mut body = at + 27 + count as u64;
        if body > limit {
            return None;
        }
        let segments = input.bytes(at + 27, count, 255)?;
        if same_stream && ((head[5] & 1 != 0) == packet.is_empty()) {
            return None;
        }
        for len in segments {
            if body + u64::from(len) > limit {
                return None;
            }
            if same_stream {
                packet.extend(input.bytes(body, usize::from(len), 255)?);
                if len != 255 {
                    if !identification {
                        return comments(&packet);
                    }
                    if !packet.starts_with(b"OpusHead") && !packet.starts_with(b"\x01vorbis") {
                        return None;
                    }
                    packet.clear();
                    identification = false;
                }
            }
            body += u64::from(len);
        }
        at = body;
    }
    None
}

fn len_field<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (len, rest) = bytes.split_first_chunk()?;
    let (data, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    *bytes = rest;
    Some(data)
}

fn comments(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut rest = bytes.strip_prefix(b"OpusTags").or_else(|| bytes.strip_prefix(b"\x03vorbis"))?;
    len_field(&mut rest)?;
    let (count, mut rest) = rest.split_first_chunk()?;
    for _ in 0..u32::from_le_bytes(*count) {
        let field = len_field(&mut rest)?;
        let key = b"METADATA_BLOCK_PICTURE=";
        if let Some((name, value)) = field.split_at_checked(key.len())
            && name.eq_ignore_ascii_case(key)
            && let Ok(value) = std::str::from_utf8(value)
            && let Ok(bytes) = base64_bounded(value, MAX_HEADER)
            && let Some((_, art)) = picture(bytes)
        {
            return Some(art);
        }
    }
    None
}
