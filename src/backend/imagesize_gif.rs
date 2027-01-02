// A GIF's frame count, from a bounded walk over its blocks. Only the metadata reader pays for it.
use super::GIF_MAGIC;
#[cfg(test)]
use crate::backend::regfile::open_regular;
use crate::backend::regfile::RegularFile;
use std::io::{BufReader, Read, Seek, SeekFrom};
#[cfg(test)]
use std::path::Path;

// The walk never goes past this offset: a GIF that has not ended by then gets no frame count.
const GIF_WALK: u64 = 16 * 1024 * 1024;

// Frames in a GIF (0 if not a GIF, malformed, truncated or past GIF_WALK), counted by skipping sub-blocks, no pixel decoded.
#[cfg(test)]
pub fn gif_frames(path: &Path) -> u32 {
    let Some(mut f) = open_regular(path) else {
        return 0;
    };
    gif_frames_from(&mut f)
}

pub(super) fn gif_frames_from(f: &mut RegularFile) -> u32 {
    let Ok(size) = f.metadata().map(|m| m.len()) else {
        return 0;
    };
    if f.seek(SeekFrom::Start(0)).is_err() {
        return 0;
    }
    gif_frame_count(&mut BufReader::new(f), size).unwrap_or(0)
}

// Skips a run of sub-blocks, each a length byte then that many bytes, ended by a zero length.
fn gif_sub_blocks<R: Read + Seek>(r: &mut BufReader<R>, pos: &mut u64, size: u64) -> Option<()> {
    loop {
        let mut len = [0u8; 1];
        r.read_exact(&mut len).ok()?;
        *pos += 1 + len[0] as u64;
        if *pos > size.min(GIF_WALK) {
            return None;
        }
        if len[0] == 0 {
            return Some(());
        }
        r.seek_relative(len[0] as i64).ok()?;
    }
}

// Sample input: "GIF89a" | screen descriptor(7, flags in its fifth byte) | [palette] | blocks: 0x21 label sub-blocks.. | 0x2C descriptor(9) [palette] lzw(1) sub-blocks.. | 0x3B
fn gif_frame_count<R: Read + Seek>(r: &mut BufReader<R>, size: u64) -> Option<u32> {
    let mut head = [0u8; 13];
    r.read_exact(&mut head).ok()?;
    if &head[..4] != GIF_MAGIC {
        return None;
    }
    let mut pos = 13u64;
    if head[10] & 0x80 != 0 {
        let table = 3u64 << ((head[10] & 7) + 1);
        pos += table;
        r.seek_relative(table as i64).ok()?;
    }
    let mut frames = 0u32;
    loop {
        if pos >= size.min(GIF_WALK) {
            return None;
        }
        let mut kind = [0u8; 1];
        r.read_exact(&mut kind).ok()?;
        pos += 1;
        match kind[0] {
            0x3B => return Some(frames),
            0x21 => {
                // The label byte, then the extension's sub-blocks.
                r.seek_relative(1).ok()?;
                pos += 1;
                gif_sub_blocks(r, &mut pos, size)?;
            }
            0x2C => {
                let mut desc = [0u8; 9];
                r.read_exact(&mut desc).ok()?;
                pos += 9;
                if desc[8] & 0x80 != 0 {
                    let table = 3u64 << ((desc[8] & 7) + 1);
                    pos += table;
                    r.seek_relative(table as i64).ok()?;
                }
                // The LZW minimum code size, then the pixel data's sub-blocks.
                r.seek_relative(1).ok()?;
                pos += 1;
                gif_sub_blocks(r, &mut pos, size)?;
                frames += 1;
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
#[path = "imagesize_gif_test_fixture.rs"]
pub(crate) mod fixture;
#[cfg(test)]
#[path = "imagesize_gif_tests.rs"]
mod tests;
