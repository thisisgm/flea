// SVG and SVGZ sizes as usvg reads the root element; SVGZ inflates under the card's own 4 MB vector bound.
pub(crate) use crate::backend::imagesvg::svg;
use crate::backend::model3d::codecs::{crc32, inflate};
use flea::ui_logic_preview_core::pixels::MAX_SVG_BYTES;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

// Sample input: 1F 8B 08 flags mtime(4) xfl os [extra] [name\0] [comment\0] [crc16] deflate | crc32 isize.
pub(crate) fn gunzip(head: &[u8], file: &mut File) -> Option<Vec<u8>> {
    let len = file.metadata().ok()?.len();
    if !(18..=MAX_SVG_BYTES).contains(&len) || *head.get(2)? != 8 {
        return None;
    }
    let mut all = head.to_vec();
    if len > all.len() as u64 {
        file.seek(SeekFrom::Start(all.len() as u64)).ok()?;
        file.take(MAX_SVG_BYTES + 1 - all.len() as u64)
            .read_to_end(&mut all)
            .ok()?;
    }
    let flags = all[3];
    let mut pos = 10;
    if flags & 4 != 0 {
        pos += 2 + usize::from(u16::from_le_bytes([*all.get(10)?, *all.get(11)?]));
    }
    for bit in [8, 16] {
        if flags & bit != 0 {
            pos += all.get(pos..)?.iter().position(|&b| b == 0)? + 1;
        }
    }
    if flags & 2 != 0 {
        pos += 2;
    }
    let tail = all.len().checked_sub(8)?;
    let size = u32::from_le_bytes(all[tail + 4..].try_into().ok()?) as u64;
    if size > MAX_SVG_BYTES {
        return None;
    }
    let text = inflate(all.get(pos..tail)?, size as usize, false).ok()?;
    (crc32(&text).to_le_bytes() == all[tail..tail + 4]).then_some(text)
}
