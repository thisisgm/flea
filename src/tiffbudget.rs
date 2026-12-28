//! First-image TIFF decode limits shared by thumbnails and previews.
use crate::backend::regfile::open_regular;
#[cfg(unix)]
use std::{fs::File, os::unix::fs::FileExt, path::Path};
#[cfg(windows)]
use std::{fs::File, os::windows::fs::FileExt, path::Path};

// A quarter of the helper's address space leaves room for conversion copies.
pub const MAX_DECODED: u64 = 512 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 100_000_000;
// Refuse a BigTIFF with more entries on disk than classic TIFF can hold.
const MAX_ENTRIES: u64 = u16::MAX as u64;
const CLASSIC_ENTRY_LEN: usize = 12;
const BIGTIFF_ENTRY_LEN: usize = 20;
const ENTRY_CHUNK: usize = 256;
// A per-sample BitsPerSample array longer than this is read only this far.
const MAX_SAMPLES_READ: u64 = 16;
const TAG_WIDTH: u16 = 256;
const TAG_HEIGHT: u16 = 257;
const TAG_BITS: u16 = 258;
const TAG_SAMPLES: u16 = 277;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const LONG8: u16 = 16;
// Header words: the classic and BigTIFF magic, then BigTIFF's offset size and its reserved word.
const CLASSIC_MAGIC: u64 = 42;
const BIGTIFF_MAGIC: u64 = 43;
const BIGTIFF_OFFSET_BYTES: u64 = 8;
const BIGTIFF_RESERVED: u64 = 0;

// The first image's size facts, as the decoder will allocate them.
#[derive(Debug, PartialEq, Eq)]
struct Facts {
    width: u64,
    height: u64,
    samples: u64,
    bits: u64,
}

impl Facts {
    fn over_budget(&self) -> bool {
        let pixels = u128::from(self.width) * u128::from(self.height);
        let sample_bytes = u128::from(self.bits.div_ceil(8).max(1));
        let decoded = pixels
            .saturating_mul(u128::from(self.samples.max(1)))
            .saturating_mul(sample_bytes);
        pixels > u128::from(MAX_PIXELS) || decoded > u128::from(MAX_DECODED)
    }
}

/// Admits a path unless its readable TIFF metadata exceeds the decode budget.
pub fn admit(path: &Path) -> bool {
    !open_regular(path).is_some_and(|file| refused_file(&file.into_inner()))
}

/// Checks an already opened source without moving its file offset.
pub fn refused_file(file: &File) -> bool {
    #[cfg(unix)]
    {
        refused(probe(&|offset, buf| file.read_exact_at(buf, offset).ok()))
    }
    #[cfg(windows)]
    {
        refused(probe(&|offset, buf| {
            let mut done = 0usize;
            while done < buf.len() {
                let n = file.seek_read(&mut buf[done..], offset + done as u64).ok()?;
                if n == 0 {
                    return None;
                }
                done += n;
            }
            Some(())
        }))
    }
}

/// Checks the same TIFF budget for input held in memory.
pub fn refused_bytes(bytes: &[u8]) -> bool {
    refused(probe(&|offset, buf| {
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(buf.len())?;
        buf.copy_from_slice(bytes.get(start..end)?);
        Some(())
    }))
}

/// TIFF and BigTIFF signatures in either byte order.
pub fn is_tiff(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+"))
}

fn refused(probe: Option<Probe>) -> bool {
    match probe {
        Some(Probe::Facts(facts)) => facts.over_budget(),
        Some(Probe::OverCap) => true,
        None => false,
    }
}

enum Probe {
    Facts(Facts),
    OverCap,
}

struct Layout {
    little: bool,
    big: bool,
}

impl Layout {
    fn uint(&self, b: &[u8]) -> u64 {
        let fold = |acc: u64, v: &u8| acc << 8 | u64::from(*v);
        if self.little {
            b.iter().rev().fold(0, fold)
        } else {
            b.iter().fold(0, fold)
        }
    }

    // Each entry holds a two-byte tag and type, then the count and value fields.
    fn entry_len(&self) -> usize {
        if self.big {
            BIGTIFF_ENTRY_LEN
        } else {
            CLASSIC_ENTRY_LEN
        }
    }

    fn value_len(&self) -> usize {
        if self.big {
            8
        } else {
            4
        }
    }
}

fn width_of(kind: u16) -> Option<usize> {
    match kind {
        SHORT => Some(2),
        LONG => Some(4),
        LONG8 => Some(8),
        _ => None,
    }
}

// Little-endian headers: "II" 2A 00 ifd(4) or "II" 2B 00 08 00 00 00 ifd(8).
fn probe(read_at: &impl Fn(u64, &mut [u8]) -> Option<()>) -> Option<Probe> {
    let mut head = [0u8; 16];
    read_at(0, &mut head[..8])?;
    let little = match &head[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let mut layout = Layout { little, big: false };
    let (ifd, count_len) = match layout.uint(&head[2..4]) {
        CLASSIC_MAGIC => (layout.uint(&head[4..8]), 2),
        BIGTIFF_MAGIC => {
            read_at(8, &mut head[8..16])?;
            if layout.uint(&head[4..6]) != BIGTIFF_OFFSET_BYTES
                || layout.uint(&head[6..8]) != BIGTIFF_RESERVED
            {
                return None;
            }
            layout.big = true;
            (layout.uint(&head[8..16]), 8)
        }
        _ => return None,
    };
    let mut count = [0u8; 8];
    read_at(ifd, &mut count[..count_len])?;
    let declared = layout.uint(&count[..count_len]);
    let mut pos = ifd.checked_add(count_len as u64)?;
    let entry_len = layout.entry_len();
    if declared > MAX_ENTRIES {
        // Verify the first excess entry exists so truncated headers still fall through.
        let last = pos.checked_add((MAX_ENTRIES + 1) * entry_len as u64 - 1)?;
        read_at(last, &mut [0u8; 1])?;
        return Some(Probe::OverCap);
    }
    let mut remaining = declared as usize;
    let mut chunk = [0u8; ENTRY_CHUNK * BIGTIFF_ENTRY_LEN];
    let (mut width, mut height) = (None, None);
    let (mut samples, mut bits) = (1, 1);
    let value_at = 4 + layout.value_len();
    while remaining > 0 {
        let take = remaining.min(ENTRY_CHUNK);
        let bytes = take * entry_len;
        read_at(pos, &mut chunk[..bytes])?;
        pos = pos.checked_add(bytes as u64)?;
        remaining -= take;
        for entry in chunk[..bytes].chunks_exact(entry_len) {
            let tag = layout.uint(&entry[..2]) as u16;
            let kind = layout.uint(&entry[2..4]) as u16;
            let Some(step) = width_of(kind) else {
                continue;
            };
            let n = layout.uint(&entry[4..value_at]);
            let field = &entry[value_at..];
            // A LONG8 cannot sit inline in a classic entry, so it names nothing this reads.
            let Some(raw) = field.get(..step) else {
                continue;
            };
            let first = layout.uint(raw);
            match tag {
                TAG_WIDTH => width = Some(first),
                TAG_HEIGHT => height = Some(first),
                TAG_SAMPLES => samples = first,
                // An out-of-line array that cannot be read leaves the whole header to the decoder.
                TAG_BITS => bits = widest(read_at, &layout, field, step, n)?,
                _ => {}
            }
        }
    }
    Some(Probe::Facts(Facts {
        width: width?,
        height: height?,
        samples,
        bits,
    }))
}

// The widest sample, read inline when the array fits the value field, else from its bounded offset.
fn widest(
    read_at: &impl Fn(u64, &mut [u8]) -> Option<()>,
    layout: &Layout,
    field: &[u8],
    step: usize,
    n: u64,
) -> Option<u64> {
    let n = usize::try_from(n.clamp(1, MAX_SAMPLES_READ)).ok()?;
    let mut values = vec![0u8; n * step];
    if n * step <= field.len() {
        values.copy_from_slice(&field[..n * step]);
    } else {
        read_at(layout.uint(field), &mut values)?;
    }
    values.chunks_exact(step).map(|v| layout.uint(v)).max()
}

#[cfg(test)]
#[path = "tiffbudget_tests.rs"]
mod tests;
