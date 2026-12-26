// Header-only, bounded sizes for the kinds imagesize.rs does not read: TIFF, ICO, HEIF containers, SVG and SVGZ.
use crate::backend::imagesize::{self, Header};
use crate::backend::imagevector::{gunzip, svg};
use crate::backend::regfile::{open_regular, RegularFile};
use flea::ui_logic_preview_core::pixels::{
    is_dxf_name, is_heif_name, is_host_decoded, is_vector_name,
};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[path = "imageformats_heif.rs"]
mod heif;

// The first bytes name the kind, and hold every ICO directory and SVG root this reads.
const PROBE: u64 = 65_536;
// A TIFF directory past this many entries is not a picture to measure.
const TIFF_ENTRIES: usize = 4096;
const TIFF_PHOTOSHOP_LAYERS: u16 = 37724;

// Opens the file for its header and known frame count (None when multi-page, animated, or uncounted).
pub(crate) fn header_and_frames(path: &Path) -> Option<(Header, Option<u32>)> {
    let mut file = open_regular(path)?;
    let mut buf = Vec::with_capacity(imagesize::PROBE);
    (&mut file)
        .take(imagesize::PROBE as u64)
        .read_to_end(&mut buf)
        .ok()?;
    let mut moved = false;
    if let Some(found) = imagesize::header_with_frames(&mut file, &buf, &mut moved) {
        return Some(found);
    }
    host_header_from(path, &mut file, &buf, &mut moved)
}

#[cfg(test)]
pub fn header(path: &Path) -> Option<Header> {
    header_and_frames(path).map(|(h, _)| h)
}

pub(crate) fn header_from(
    path: &Path,
    reg: &mut RegularFile,
    initial: &[u8],
    moved: &mut bool,
) -> Option<(Header, u32)> {
    if let Some(found) = imagesize::header_from(reg, initial, moved) {
        return Some(found);
    }
    let (header, _) = host_header_from(path, reg, initial, moved)?;
    Some((header, 0))
}

fn host_header_from(
    path: &Path,
    reg: &mut RegularFile,
    initial: &[u8],
    moved: &mut bool,
) -> Option<(Header, Option<u32>)> {
    // Only the names Quick Look decodes itself are measured here: a DNG is TIFF inside, and its RAW facts stand.
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !is_host_decoded(name) {
        return None;
    }
    let mut head = initial.to_vec();
    let rest = PROBE.saturating_sub(head.len() as u64);
    if rest > 0 {
        if *moved {
            reg.seek(SeekFrom::Start(initial.len() as u64)).ok()?;
        }
        *moved = true;
        (&mut *reg).take(rest).read_to_end(&mut head).ok()?;
    }
    // Each name takes the decoder the card picks for it: the SVG renderer, libheif, or the image crate's TIFF and ICO.
    let file = reg.as_file_mut();
    let (w, h, orientation, frames) = if is_vector_name(name) {
        let (w, h, o) = if head.starts_with(&[0x1f, 0x8b]) {
            *moved = true;
            svg(&gunzip(&head, file)?)?
        } else {
            svg(&head)?
        };
        (w, h, o, Some(1))
    } else if is_dxf_name(name) {
        let (w, h) = flea::dxf::header_aspect(&head)?;
        (w, h, 1, Some(1))
    } else if is_heif_name(name) {
        if head.get(4..8) != Some(b"ftyp") || !heif::heif_brand(&head) {
            return None;
        }
        *moved = true;
        let (w, h, o, single_image) = heif::avif(file)?;
        let frames = (!heif::heif_sequence(&head) && single_image).then_some(1);
        (w, h, o, frames)
    } else if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        *moved = true;
        let (w, h, o, single_page) = tiff(file)?;
        (w, h, o, single_page.then_some(1))
    } else if head.starts_with(&[0, 0, 1, 0]) {
        *moved = true;
        let (w, h, o, count) = ico(&head, file)?;
        (w, h, o, (count == 1).then_some(1))
    } else {
        return None;
    };
    (w > 0 && h > 0).then_some((
        Header {
            width: w,
            height: h,
            orientation,
        },
        frames,
    ))
}

fn at<const N: usize>(file: &mut (impl Read + Seek), offset: u64) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut b).ok()?;
    Some(b)
}

// Sample input: "II" 2A 00 | IFD offset(4) ... IFD: count(2), then 12-byte entries tag(2) type(2) count(4) value(4).
fn tiff(file: &mut (impl Read + Seek)) -> Option<(u32, u32, u8, bool)> {
    let little = at::<2>(file, 0)? == *b"II";
    let u16_of = |b: [u8; 2]| {
        if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    };
    let u32_of = |b: [u8; 4]| {
        if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    let ifd = u64::from(u32_of(at::<4>(file, 4)?));
    let count = usize::from(u16_of(at::<2>(file, ifd)?));
    if count > TIFF_ENTRIES {
        return None;
    }
    let mut table = vec![0u8; count * 12];
    file.read_exact(&mut table).ok()?;
    let mut next_ifd = [0u8; 4];
    let mut single_page = file.read_exact(&mut next_ifd).is_ok() && u32_of(next_ifd) == 0;
    let (mut w, mut h, mut orientation) = (None, None, 1u8);
    for entry in table.as_chunks::<12>().0 {
        let tag = u16_of([entry[0], entry[1]]);
        // Tag 37724 (ImageSourceData, type UNDEFINED) makes ImageMagick decode Photoshop layers as extra images.
        if tag == TIFF_PHOTOSHOP_LAYERS {
            single_page = false;
            continue;
        }
        // SHORT holds its value in the first two bytes of the value field, LONG in all four.
        let value = match u16_of([entry[2], entry[3]]) {
            3 => u32::from(u16_of([entry[8], entry[9]])),
            4 => u32_of([entry[8], entry[9], entry[10], entry[11]]),
            _ => continue,
        };
        match tag {
            256 => w = Some(value),
            257 => h = Some(value),
            // The card's decoder turns the TIFF by this tag, so the card fits the turned sides.
            274 if (1..=8).contains(&value) => orientation = value as u8,
            _ => {}
        }
    }
    Some((w?, h?, orientation, single_page))
}

// Sample input: 00 00 01 00 count(2) | 16-byte entries w h colours 0 planes(2) bpp(2) size(4) offset(4).
// The image crate's choice: the deepest colour, then the largest area, starting from the last entry.
fn ico(head: &[u8], file: &mut (impl Read + Seek)) -> Option<(u32, u32, u8, usize)> {
    let count = usize::from(u16::from_le_bytes([*head.get(4)?, *head.get(5)?]));
    let side = |b: u8| if b == 0 { 256 } else { u32::from(b) };
    let entries: Vec<&[u8]> = (0..count)
        .map(|i| head.get(6 + 16 * i..22 + 16 * i))
        .collect::<Option<_>>()?;
    let score = |e: &[u8]| (u16::from_le_bytes([e[6], e[7]]), side(e[0]) * side(e[1]));
    let (last, rest) = entries.split_last()?;
    let mut best = (score(last), *last);
    for entry in rest {
        if score(entry) > best.0 {
            best = (score(entry), *entry);
        }
    }
    let (_, entry) = best;
    let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
    let start = at::<24>(file, u64::from(offset));
    // A PNG entry is measured by its own header; a bitmap entry by the directory.
    match start {
        Some(png) if png.starts_with(b"\x89PNG\r\n\x1a\n") => {
            let (w, h) = imagesize::from_header(&png)?;
            Some((w, h, 1, count))
        }
        _ => Some((side(entry[0]), side(entry[1]), 1, count)),
    }
}

#[cfg(test)]
#[path = "imageformats_tests.rs"]
mod tests;
