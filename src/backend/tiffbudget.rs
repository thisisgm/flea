// Refuses a TIFF or BigTIFF whose decoded first image cannot fit the thumbnail sandbox, before any helper is spawned.
use crate::backend::imgthumb::MAX_PIXELS;
use crate::backend::regfile::open_regular;
use crate::backend::thumbcache::uri_for;
use crate::backend::thumbs::{record_failure_for, Job, Tables};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

// A quarter of the helper's 2 GiB address space, so the decoder's conversion copies and its own code still fit.
pub(crate) const MAX_DECODED: u128 = 512 * 1024 * 1024;
// Classic TIFF holds at most 65,535 entries; BigTIFF directories past that cap are refused once present on disk.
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
pub(crate) struct Facts {
    pub width: u64,
    pub height: u64,
    pub samples: u64,
    pub bits: u64,
}

impl Facts {
    pub(crate) fn over_budget(&self) -> bool {
        let pixels = u128::from(self.width) * u128::from(self.height);
        let sample_bytes = u128::from(self.bits.div_ceil(8).max(1));
        let decoded = pixels
            .saturating_mul(u128::from(self.samples.max(1)))
            .saturating_mul(sample_bytes);
        pixels > u128::from(MAX_PIXELS) || decoded > MAX_DECODED
    }
}

// False only for a TIFF over budget, after its fail marker is written; anything unreadable is left to the decoder.
pub(crate) fn admit(tables: &Tables, job: &Job) -> bool {
    if !image_mime(tables, &job.mime) || !refused(&job.path) {
        return true;
    }
    record_failure_for(
        &tables.cache,
        &uri_for(&job.path),
        job.mtime,
        tables.specs.fingerprint(),
        job.trash_identity.as_deref(),
    );
    false
}

// Only image types are opened here: image helpers sniff TIFF magic under other extensions, while videos and documents pay no read.
pub(crate) fn image_mime(tables: &Tables, mime: &str) -> bool {
    tables
        .aliases
        .canonical(mime)
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("image/"))
}

pub(crate) fn refused(path: &Path) -> bool {
    match open_regular(path).and_then(|f| probe(&mut f.into_inner())) {
        Some(Probe::Facts(f)) => f.over_budget(),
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

    // Classic entries are tag(2) type(2) count(4) value(4); BigTIFF entries are tag(2) type(2) count(8) value(8).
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

fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> Option<()> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(buf).ok()
}

fn width_of(kind: u16) -> Option<usize> {
    match kind {
        SHORT => Some(2),
        LONG => Some(4),
        LONG8 => Some(8),
        _ => None,
    }
}

// Sample input: "II" 2A 00 ifd(4) or "II" 2B 00 08 00 00 00 ifd(8), either order; the directory may sit at the end of the file.
#[cfg(test)]
pub(crate) fn facts(file: &mut File) -> Option<Facts> {
    match probe(file) {
        Some(Probe::Facts(f)) => Some(f),
        _ => None,
    }
}

fn probe(file: &mut File) -> Option<Probe> {
    let mut head = [0u8; 16];
    read_at(file, 0, &mut head[..8])?;
    let little = match &head[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let mut layout = Layout { little, big: false };
    let (ifd, count_len) = match layout.uint(&head[2..4]) {
        CLASSIC_MAGIC => (layout.uint(&head[4..8]), 2),
        BIGTIFF_MAGIC => {
            read_at(file, 8, &mut head[8..16])?;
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
    read_at(file, ifd, &mut count[..count_len])?;
    let declared = layout.uint(&count[..count_len]);
    let mut pos = ifd.checked_add(count_len as u64)?;
    let entry_len = layout.entry_len();
    if declared > MAX_ENTRIES {
        // Confirm at least MAX_ENTRIES + 1 entries exist on disk so truncated garbage still falls through.
        let last = pos.checked_add((MAX_ENTRIES + 1) * entry_len as u64 - 1)?;
        read_at(file, last, &mut [0u8; 1])?;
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
        read_at(file, pos, &mut chunk[..bytes])?;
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
                TAG_BITS => bits = widest(file, &layout, field, step, n)?,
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
fn widest(file: &mut File, layout: &Layout, field: &[u8], step: usize, n: u64) -> Option<u64> {
    let n = usize::try_from(n.clamp(1, MAX_SAMPLES_READ)).ok()?;
    let mut values = vec![0u8; n * step];
    if n * step <= field.len() {
        values.copy_from_slice(&field[..n * step]);
    } else {
        read_at(file, layout.uint(field), &mut values)?;
    }
    values.chunks_exact(step).map(|v| layout.uint(v)).max()
}

#[cfg(test)]
#[path = "tiffbudget_tests.rs"]
mod tests;
