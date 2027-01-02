// The RAW container walker: embedded JPEG previews and the EXIF facts of a camera RAW, from headers and directories only.
use std::io::Read;
use std::path::Path;

#[path = "rawbuf.rs"]
mod rawbuf;
pub(crate) use rawbuf::{Ctx, SofReader};

// One candidate's SOF walk never ranges past this, and neither does the APP1 scan.
pub(crate) const JPEG_PREFIX: u64 = 262_144;
// Header and directory bytes read per file in total; SOF-walk bytes are counted separately.
pub(crate) const HEADER_BUDGET: usize = 1_048_576;
// SOF-walk bytes pulled per file across all candidates; then validation stops, not the file.
pub(crate) const SOF_BUDGET: usize = 1_048_576;
// Box payload and RAF prefix bytes pulled per file in total; then those reads stop, not the file.
pub(crate) const BLOB_BUDGET: usize = 1_048_576;
// No read issues more than this in one call, so no allocation comes from an untrusted count.
pub(crate) const MAX_BLOB: u64 = 1_048_576;
// More candidates than this are never validated; a real file holds a handful.
pub(crate) const MAX_CANDIDATES: usize = 16;

// Sample input: a TIFF header "II*\0" ... or a BMFF "ftyp" ... "crx ".
const TIFF_LE: &[u8] = b"II*\x00";
const TIFF_BE: &[u8] = b"MM\x00*";
const ORF_A: &[u8] = b"IIRO";
const ORF_B: &[u8] = b"IIRS";
const RW2_MAGIC: &[u8] = b"IIU\x00";
const RAF_MAGIC: &[u8] = b"FUJIFILMCCD-RAW ";
const CR3_FTYP: &[u8] = b"ftyp";
const CR3_BRAND: &[u8] = b"crx ";

pub use flea::rawname::is_raw_name;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preview {
    pub offset: u64,
    pub length: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawFacts {
    pub make: Option<String>,
    pub model: Option<String>,
    pub lens: Option<String>,
    pub exposure: Option<(u32, u32)>,
    pub f_number: Option<(u32, u32)>,
    pub iso: Option<u32>,
    pub focal_mm: Option<(u32, u32)>,
    pub taken: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub orientation: Option<u16>,
}

pub(crate) struct ThumbChoice {
    pub preview: Preview,
    pub is_largest: bool,
}

// Walks the candidate's segments through a reader capped at its span, so a preview costs its headers, and the SOF marker is the verdict.
fn sof_first<R: Read>(r: &mut R) -> Option<(u8, u32, u32)> {
    let mut two = [0u8; 2];
    r.read_exact(&mut two).ok()?;
    if two != [0xFF, 0xD8] {
        return None;
    }
    let mut one = [0u8; 1];
    let mut scratch = [0u8; 8192];
    loop {
        loop {
            r.read_exact(&mut one).ok()?;
            if one[0] == 0xFF {
                break;
            }
        }
        let m = loop {
            r.read_exact(&mut one).ok()?;
            if one[0] != 0xFF {
                break one[0];
            }
        };
        if m == 0x00 {
            return None;
        }
        if m == 0x01 || (0xD0..=0xD8).contains(&m) {
            continue;
        }
        if m == 0xDA || m == 0xD9 {
            return None;
        }
        let mut lb = [0u8; 2];
        r.read_exact(&mut lb).ok()?;
        let ln = u16::from_be_bytes(lb) as u64;
        if ln < 2 {
            return None;
        }
        let frame = (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC;
        if frame {
            let mut head = [0u8; 5];
            r.read_exact(&mut head).ok()?;
            let h = u16::from_be_bytes([head[1], head[2]]) as u32;
            let w = u16::from_be_bytes([head[3], head[4]]) as u32;
            return Some((m, w, h));
        }
        // Skipped by discarding rather than seeking, so the span still bounds the total.
        let mut to_go = ln - 2;
        while to_go > 0 {
            let n = to_go.min(scratch.len() as u64) as usize;
            r.read_exact(&mut scratch[..n]).ok()?;
            to_go -= n as u64;
        }
    }
}

// A candidate is valid only if its first frame is Huffman-coded (SOF0, SOF1, SOF2); SOF3 and the arithmetic frames hold raw sensor data.
pub(crate) fn preview_dims(ctx: &mut Ctx, off: u64, len: u64) -> Option<(u32, u32)> {
    // A span running past the end of the file is a cut file, not a preview.
    if len < 20 || ctx.sof_left == 0 || !matches!(off.checked_add(len), Some(end) if end <= ctx.len) {
        return None;
    }
    let span = len.min(JPEG_PREFIX).min(ctx.sof_left as u64);
    if span < 20 {
        return None;
    }
    let (spent, found) = {
        let mut r = SofReader::new(ctx, off, span);
        let found = sof_first(&mut r);
        (r.pos() - off, found)
    };
    ctx.sof_left = ctx.sof_left.saturating_sub(spent as usize);
    let (m, w, h) = found?;
    if m == 0xC0 || m == 0xC1 || m == 0xC2 {
        Some((w, h))
    } else {
        None
    }
}

// Width-to-height ratio within 1% in exact integer arithmetic, rejecting 4:3 cropped or letterboxed thumbs.
fn same_shape(cand: &Preview, largest: &Preview) -> bool {
    if cand.width == 0 || cand.height == 0 || largest.width == 0 || largest.height == 0 {
        return false;
    }
    let lhs = u128::from(cand.width) * u128::from(largest.height);
    let rhs = u128::from(largest.width) * u128::from(cand.height);
    lhs.abs_diff(rhs).saturating_mul(100) <= rhs
}

// Picks the largest preview, or for thumbnails the smallest same-shape preview at least min_edge wide/tall.
fn choose_for(ctx: &mut Ctx, cands: &[(u64, u64)], min_edge: Option<u32>) -> Option<ThumbChoice> {
    let mut valid: Vec<Preview> = Vec::new();
    let mut largest_idx: Option<usize> = None;
    for &(off, len) in cands.iter().take(MAX_CANDIDATES) {
        let Some((width, height)) = preview_dims(ctx, off, len) else {
            continue;
        };
        let idx = valid.len();
        let px = width as u64 * height as u64;
        let wins = match largest_idx {
            None => true,
            Some(li) => {
                let b = &valid[li];
                let bp = b.width as u64 * b.height as u64;
                px > bp || (px == bp && len > b.length)
            }
        };
        if wins {
            largest_idx = Some(idx);
        }
        valid.push(Preview {
            offset: off,
            length: len,
            width,
            height,
        });
    }
    let li = largest_idx?;
    let pick = match min_edge {
        None => li,
        Some(edge) => valid
            .iter()
            .enumerate()
            .filter(|(_, c)| c.width.max(c.height) >= edge && same_shape(c, &valid[li]))
            .min_by_key(|(_, c)| (u64::from(c.width) * u64::from(c.height), c.length))
            .map_or(li, |(i, _)| i),
    };
    let is_largest = valid[pick] == valid[li];
    Some(ThumbChoice {
        preview: valid.swap_remove(pick),
        is_largest,
    })
}

fn is_tiff(head: &[u8]) -> bool {
    head.starts_with(TIFF_LE)
        || head.starts_with(TIFF_BE)
        || head.starts_with(ORF_A)
        || head.starts_with(ORF_B)
        || head.starts_with(RW2_MAGIC)
}

fn walk_container(ctx: &mut Ctx) -> Option<(Vec<(u64, u64)>, RawFacts)> {
    let head = ctx.read_at(0, 16)?;
    if head.starts_with(RAF_MAGIC) {
        return super::rawraf::inspect_file(ctx);
    }
    if head.len() >= 12 && &head[4..8] == CR3_FTYP && &head[8..12] == CR3_BRAND {
        return super::rawbmff::inspect_file(ctx);
    }
    if is_tiff(&head) {
        return super::rawtiff::inspect_file(ctx);
    }
    None
}

// Sample input: the file's first 16 bytes, which carry every magic this walker dispatches on.
pub(crate) fn inspect_open(path: &Path) -> Option<(Option<Preview>, RawFacts, Ctx)> {
    let mut ctx = Ctx::open(path)?;
    let (cands, facts) = walk_container(&mut ctx)?;
    Some((choose_for(&mut ctx, &cands, None).map(|c| c.preview), facts, ctx))
}

pub(crate) fn inspect_for_thumb(
    path: &Path,
    min_edge: u32,
) -> Option<(Option<ThumbChoice>, RawFacts, Ctx)> {
    let mut ctx = Ctx::open(path)?;
    let (cands, facts) = walk_container(&mut ctx)?;
    Some((choose_for(&mut ctx, &cands, Some(min_edge)), facts, ctx))
}

pub fn inspect(path: &Path) -> Option<(Option<Preview>, RawFacts)> {
    let (preview, facts, _) = inspect_open(path)?;
    Some((preview, facts))
}

pub(crate) fn inspect_verified(path: &Path, expected: (u64, u64)) -> Option<(Option<Preview>, RawFacts)> {
    let mut ctx = Ctx::open_verified(path, expected)?;
    let (cands, facts) = walk_container(&mut ctx)?;
    Some((choose_for(&mut ctx, &cands, None).map(|c| c.preview), facts))
}

#[cfg(test)]
#[path = "rawembed_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "rawshape_tests.rs"]
mod shape_tests;
#[cfg(test)]
#[path = "rawhard_tests.rs"]
mod hard_tests;
