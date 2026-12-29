//! What the preview pane shows beside a file (`meta`): picture size, line count, folder or archive contents,
//! and where a link points. Only headers are read for pictures.
use super::archive;
use super::listing::Listing;
use super::platform::Os;
use crate::json::escape;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const HEADER_SNIFF_BYTES: usize = 64 * 1024;
const MAX_COUNTED: u64 = 512 * 1024;

pub enum AskKind {
    Dir { hidden: bool },
    File { archive: bool, text: bool },
}

pub struct Ask {
    pub row: usize,
    pub token: u64,
    /// The row's file, unless the listing moved on.
    pub path: Option<PathBuf>,
    pub kind: AskKind,
    pub size: u64,
}

#[derive(Default)]
struct Details {
    size: (u32, u32),
    entries: usize,
    names: Vec<String>,
    lines: usize,
    target: String,
    target_dir: bool,
    failed: bool,
}

impl Ask {
    fn details(&self) -> Details {
        let mut found = Details::default();
        let Some(path) = &self.path else {
            return found;
        };
        if let Ok(target) = fs::read_link(path) {
            found.target = Os::to_wire(&target);
            found.target_dir = path.is_dir();
        }
        match self.kind {
            AskKind::Dir { hidden } => {
                if let Ok(listing) = Listing::read(Some(path), hidden) {
                    found.entries = listing.len();
                    let first = (0..listing.len())
                        .take(24)
                        .filter_map(|at| Some((listing.name(at)?, listing.is_dir(at))));
                    found.names = first
                        .map(|(name, dir)| format!(r#"{{"n":"{}","d":{dir}}}"#, escape(name)))
                        .collect();
                }
            }
            AskKind::File { archive, text } => {
                if let Some(size) = dimensions(path) {
                    found.size = size;
                } else if archive && archive::is_archive(&path.to_string_lossy()) {
                    match archive::entries(path) {
                        Some((count, names)) => (found.entries, found.names) = (count, names),
                        None => found.failed = true,
                    }
                } else if text && self.size <= MAX_COUNTED {
                    found.lines = fs::read_to_string(path).map_or(0, |s| s.lines().count());
                }
            }
        }
        found
    }

    pub fn reply(&self) -> String {
        let found = self.details();
        format!(
            r#"{{"t":"meta","row":{},"token":{},"w":{},"h":{},"orient":1,"ms":0,"rate":0,"entries":{},"unpacked":0,"afailed":{},"names":[{}],"lines":{},"partial":false,"lfailed":false,"frames":0,"photo":null,"target":"{}","targetdir":{},"raw":null,"owner":"{}"}}"#,
            self.row,
            self.token,
            found.size.0,
            found.size.1,
            found.entries,
            found.failed,
            found.names.join(","),
            found.lines,
            escape(&found.target),
            found.target_dir,
            escape(&Os::user_name()),
        )
    }
}

fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let mut f = File::open(path).ok()?;
    let mut buf = [0u8; HEADER_SNIFF_BYTES];
    let n = f.read(&mut buf).ok()?;
    let data = &buf[..n];
    if data.len() < 12 {
        return None;
    }

    // PNG: 8-byte signature + IHDR chunk (width @ 16..20, height @ 20..24)
    if data.len() >= 24 && data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes(data[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(data[20..24].try_into().ok()?);
        return (w > 0 && h > 0).then_some((w, h));
    }

    // GIF87a / GIF89a
    if (data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) && data.len() >= 10 {
        let w = u16::from_le_bytes(data[6..8].try_into().ok()?) as u32;
        let h = u16::from_le_bytes(data[8..10].try_into().ok()?) as u32;
        return (w > 0 && h > 0).then_some((w, h));
    }

    // BMP
    if data.starts_with(b"BM") && data.len() >= 26 {
        let w = i32::from_le_bytes(data[18..22].try_into().ok()?);
        let h = i32::from_le_bytes(data[22..26].try_into().ok()?);
        if w > 0 && h != 0 {
            return Some((w as u32, h.unsigned_abs()));
        }
    }

    // WebP (VP8X / VP8L / VP8 )
    if data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" && data.len() >= 30 {
        let chunk = &data[12..16];
        if chunk == b"VP8X" && data.len() >= 30 {
            let w = 1 + u32::from_le_bytes([data[24], data[25], data[26], 0]);
            let h = 1 + u32::from_le_bytes([data[27], data[28], data[29], 0]);
            return Some((w, h));
        }
        if chunk == b"VP8L" && data.len() >= 25 && data[20] == 0x2f {
            let bits = u32::from_le_bytes([data[21], data[22], data[23], data[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            return Some((w, h));
        }
        if chunk == b"VP8 " && data.len() >= 30 && &data[23..26] == b"\x9d\x01\x2a" {
            let w = (u16::from_le_bytes([data[26], data[27]]) & 0x3FFF) as u32;
            let h = (u16::from_le_bytes([data[28], data[29]]) & 0x3FFF) as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
    }

    // ICO (first directory entry)
    if data.starts_with(b"\x00\x00\x01\x00") && data.len() >= 10 {
        let w = if data[6] == 0 { 256 } else { data[6] as u32 };
        let h = if data[7] == 0 { 256 } else { data[7] as u32 };
        return Some((w, h));
    }

    // JPEG: scan SOI + markers until SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15
    if data.starts_with(b"\xff\xd8") {
        let mut i = 2usize;
        while i + 4 < data.len() {
            if data[i] != 0xff {
                i += 1;
                continue;
            }
            while i < data.len() && data[i] == 0xff {
                i += 1;
            }
            if i >= data.len() {
                break;
            }
            let marker = data[i];
            i += 1;
            if marker == 0xd9 || marker == 0xda {
                break;
            }
            if (0xd0..=0xd8).contains(&marker) || marker == 0x01 {
                continue;
            }
            if i + 2 > data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > data.len() {
                break;
            }
            let is_sof = matches!(
                marker,
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
            );
            if is_sof && i + 7 <= data.len() {
                let h = u16::from_be_bytes([data[i + 3], data[i + 4]]) as u32;
                let w = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += seg_len;
        }
    }

    None
}
