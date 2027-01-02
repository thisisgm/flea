// Pixel dimensions and orientation come from a header and bounded metadata walks. This probe never decodes pixels.
use crate::backend::regfile::{open_regular, RegularFile};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[path = "imagesize_gif.rs"]
mod gif_walk;
#[cfg(test)]
pub(crate) use gif_walk::{fixture as gif_fixture, gif_frames};

// Enough for every header but a JPEG's, whose frame can sit behind tens of kilobytes of EXIF.
pub(crate) const PROBE: usize = 8192;

// PNG's IHDR width and height sit at a fixed offset.
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const GIF_MAGIC: &[u8] = b"GIF8";
const BMP_MAGIC: &[u8] = b"BM";
const RIFF_MAGIC: &[u8] = b"RIFF";
const WEBP_MAGIC: &[u8] = b"WEBP";

// Stored pixels plus the EXIF orientation a viewer turns them by (1 unless named; 5 to 8 swap sides), needed before Qt is asked for a size.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
}

pub fn header(path: &Path) -> Option<Header> {
    let mut f = open_regular(path)?;
    let mut buf = Vec::with_capacity(PROBE);
    (&mut f).take(PROBE as u64).read_to_end(&mut buf).ok()?;
    probe_header(&mut f, &buf, &mut false, false).map(|(h, _)| h)
}

// The metadata reader's form, which also counts a GIF's frames. That walk reads up to GIF_WALK, so header() never takes it.
pub fn header_from(f: &mut RegularFile, buf: &[u8], moved: &mut bool) -> Option<(Header, u32)> {
    let (found, _) = probe_header(f, buf, moved, false)?;
    if !buf.starts_with(GIF_MAGIC) {
        return Some((found, 0));
    }
    *moved = true;
    Some((found, gif_walk::gif_frames_from(f)))
}

// Frame count for memory estimation: Some(n) when exact, None when animated or uncounted.
pub fn header_with_frames(
    f: &mut RegularFile,
    buf: &[u8],
    moved: &mut bool,
) -> Option<(Header, Option<u32>)> {
    let (found, apng) = probe_header(f, buf, moved, true)?;
    let frames = if buf.starts_with(GIF_MAGIC) {
        *moved = true;
        let gif_frames = gif_walk::gif_frames_from(f);
        (gif_frames > 0).then_some(gif_frames)
    } else if apng || webp_animated(buf) {
        None
    } else {
        Some(1)
    };
    Some((found, frames))
}

// WebP VP8X flags sit at byte 20; bit 1 (0x02) marks an animated container.
fn webp_animated(b: &[u8]) -> bool {
    b.len() >= 21
        && b.starts_with(RIFF_MAGIC)
        && b.get(8..12) == Some(WEBP_MAGIC)
        && b.get(12..16) == Some(b"VP8X")
        && b[20] & 0x02 != 0
}

fn probe_header(
    f: &mut RegularFile,
    buf: &[u8],
    moved: &mut bool,
    check_apng: bool,
) -> Option<(Header, bool)> {
    // Issue 90, nixfred: a camera writes an EXIF segment of tens of kilobytes carrying its preview, and the frame header sits behind it, so a JPEG's chain is walked over the file and not the probe.
    if buf.starts_with(&[0xFF, 0xD8]) {
        *moved = true;
        f.seek(SeekFrom::Start(2)).ok()?;
        // Buffered, because the walk resyncs a byte at a time and a raw File makes that a syscall each.
        return jpeg_header(&mut BufReader::new(f)).map(|h| (h, false));
    }
    let (width, height) = from_header(buf)?;
    let (orientation, apng) = if !buf.starts_with(PNG_MAGIC) {
        (NO_TURN, false)
    } else if check_apng {
        *moved = true;
        let (o, anim) = png_scan(f, true);
        (o.unwrap_or(NO_TURN), anim)
    } else {
        *moved = true;
        (png_orientation(f).unwrap_or(NO_TURN), false)
    };
    Some((
        Header {
            width,
            height,
            orientation,
        },
        apng,
    ))
}

#[cfg(test)]
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    header(path).map(|h| (h.width, h.height))
}

pub fn from_header(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(PNG_MAGIC) {
        return png(b);
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        // The same walk, so bytes in hand and a file on disk decode a JPEG by one rule and not two.
        return jpeg(&mut std::io::Cursor::new(&b[2..]));
    }
    if b.starts_with(GIF_MAGIC) {
        return gif(b);
    }
    if b.starts_with(BMP_MAGIC) {
        return bmp(b);
    }
    if b.len() > 12 && b.starts_with(RIFF_MAGIC) && &b[8..12] == WEBP_MAGIC {
        return webp(b);
    }
    None
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]) as u32)
}

// Sample input: 89 50 4E 47 0D 0A 1A 0A | 00 00 00 0D "IHDR" | width(4) height(4)
fn png(b: &[u8]) -> Option<(u32, u32)> {
    if b.get(12..16)? != b"IHDR" {
        return None;
    }
    Some((be32(b, 16)?, be32(b, 20)?))
}

// Limit the number of chunk headers before IDAT. The TIFF reader is separately bounded by the eXIf chunk length.
const PNG_CHUNKS: usize = 8192;
const PNG_CHUNK_HEADER_BYTES: usize = 8;
const PNG_CRC_BYTES: usize = 4;

// Sample input: PNG signature | IHDR | length(4) "eXIf" TIFF payload CRC(4) | IDAT.
pub fn png_orientation(file: &mut (impl Read + Seek)) -> Option<u8> {
    png_scan(file, false).0
}

fn png_scan(file: &mut (impl Read + Seek), check_apng: bool) -> (Option<u8>, bool) {
    if file.seek(SeekFrom::Start(PNG_MAGIC.len() as u64)).is_err() {
        return (None, check_apng);
    }
    let mut reader = BufReader::new(file);
    let (mut orientation, mut seen_exif, mut animated) = (None, false, false);
    for _ in 0..PNG_CHUNKS {
        let mut chunk = [0u8; PNG_CHUNK_HEADER_BYTES];
        if reader.read_exact(&mut chunk).is_err() {
            return (orientation, animated);
        }
        let len = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let skip = i64::from(len) + PNG_CRC_BYTES as i64;
        match &chunk[4..] {
            b"eXIf" => {
                let Ok(start) = reader.stream_position() else {
                    return (orientation, check_apng || animated);
                };
                if reader.seek_relative(i64::from(len)).is_err()
                    || reader.read_exact(&mut [0; PNG_CRC_BYTES]).is_err()
                {
                    return (orientation, animated);
                }
                if !seen_exif {
                    seen_exif = true;
                    if reader.seek(SeekFrom::Start(start)).is_ok() {
                        orientation = read_exif_orientation(&mut reader, u64::from(len));
                    }
                }
                if !check_apng || animated {
                    return (orientation, animated);
                }
                let next = start.checked_add(u64::from(len) + PNG_CRC_BYTES as u64);
                if next.is_none_or(|pos| reader.seek(SeekFrom::Start(pos)).is_err()) {
                    return (orientation, true);
                }
            }
            b"acTL" => {
                animated = true;
                if seen_exif || reader.seek_relative(skip).is_err() {
                    return (orientation, true);
                }
            }
            b"IDAT" | b"IEND" => return (orientation, animated),
            _ if reader.seek_relative(skip).is_err() => return (orientation, animated),
            _ => {}
        }
    }
    (orientation, check_apng || animated)
}

// A camera's EXIF preview is tens of kilobytes; corner: a frame header past this megabyte is not found.
const JPEG_WALK: u64 = 1024 * 1024;

// One byte, and the walk's own bound with it: a file that never names a marker must not be read whole.
fn step<R: Read>(r: &mut R, walked: &mut u64) -> Option<u8> {
    if *walked >= JPEG_WALK {
        return None;
    }
    let mut byte = [0u8; 1];
    r.read_exact(&mut byte).ok()?;
    *walked += 1;
    Some(byte[0])
}

fn jpeg<R: Read + Seek>(r: &mut R) -> Option<(u32, u32)> {
    jpeg_header(r).map(|h| (h.width, h.height))
}

// Sample input: FF D8 | FF C0 <len:2> <precision:1> <height:2> <width:2> ..., with any number of other FF xx segments before that frame header, one of which may be the APP1 carrying EXIF.
fn jpeg_header<R: Read + Seek>(r: &mut R) -> Option<Header> {
    let mut walked: u64 = 0;
    let mut orientation: Option<u8> = None;
    loop {
        // Any run of FF is padding before the marker, so only the byte that ends the run is one.
        while step(r, &mut walked)? != 0xFF {}
        let marker = loop {
            let b = step(r, &mut walked)?;
            if b != 0xFF {
                break b;
            }
        };
        // TEM, the restart markers and a repeated SOI stand alone: no length follows them.
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        // A scan or the end of the image: no frame header is coming, and past here is entropy-coded.
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let len = u16::from_be_bytes([step(r, &mut walked)?, step(r, &mut walked)?]);
        if len < 2 {
            return None;
        }
        // A frame header, except the four that are not: DHT, JPG, DAC and the restart markers.
        let is_frame =
            (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC;
        if is_frame {
            // Sample input, a frame header after its length: precision(1) | height(2) | width(2), big endian.
            let mut head = [0u8; 5];
            r.read_exact(&mut head).ok()?;
            let height = u16::from_be_bytes([head[1], head[2]]) as u32;
            let width = u16::from_be_bytes([head[3], head[4]]) as u32;
            return Some(Header {
                width,
                height,
                orientation: orientation.unwrap_or(NO_TURN),
            });
        }
        let mut body = u64::from(len) - 2;
        // The first APP1 named Exif carries the orientation near its start, so only its head is read, in this same walk.
        if marker == APP1 && orientation.is_none() {
            let take = body.min(EXIF_HEAD);
            // The head is read rather than stepped over, so the walk bound is checked first: APP1s with no frame still give up at the bound.
            if walked + take > JPEG_WALK {
                return None;
            }
            let mut head = vec![0u8; take as usize];
            r.read_exact(&mut head).ok()?;
            walked += head.len() as u64;
            body -= head.len() as u64;
            if let Some(tiff) = head.strip_prefix(EXIF_MAGIC) {
                orientation = Some(exif_orientation(tiff).unwrap_or(NO_TURN));
            }
        }
        // Seeked rather than read: an EXIF segment is tens of kilobytes and none of it is wanted.
        walked += body;
        if walked > JPEG_WALK {
            return None;
        }
        r.seek(SeekFrom::Current(body as i64)).ok()?;
    }
}

// EXIF's orientation 1 is "as stored"; it is also the answer for every file that names none.
const NO_TURN: u8 = 1;
const APP1: u8 = 0xE1;
const EXIF_MAGIC: &[u8] = b"Exif\0\0";
// IFD0 follows the TIFF header, in the first hundreds of bytes of the segment in every camera file seen.
const EXIF_HEAD: u64 = 4096;
const ORIENTATION_TAG: u16 = 0x0112;
const TIFF_MAGIC: u16 = 42;
const IFD_ENTRY_BYTES: usize = 12;

fn exif_orientation(tiff: &[u8]) -> Option<u8> {
    read_exif_orientation(&mut std::io::Cursor::new(tiff), tiff.len() as u64)
}

// Sample input: "II" 2A 00 | IFD0 offset(4) | count(2) | tag(2) type(2) count(4) value(4).
fn read_exif_orientation(reader: &mut (impl Read + Seek), len: u64) -> Option<u8> {
    let start = reader.stream_position().ok()?;
    let mut header = [0; 8];
    if len < header.len() as u64 {
        return None;
    }
    reader.read_exact(&mut header).ok()?;
    let little = match &header[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_from = if little {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    let u32_from = if little {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    };
    if u16_from(header[2..4].try_into().ok()?) != TIFF_MAGIC {
        return None;
    }
    let ifd = u64::from(u32_from(header[4..].try_into().ok()?));
    if ifd < header.len() as u64 {
        return None;
    }
    let remaining = len.checked_sub(ifd)?;
    reader.seek(SeekFrom::Start(start.checked_add(ifd)?)).ok()?;
    let mut bounded = BufReader::new(reader.take(remaining));
    let mut count = [0; 2];
    bounded.read_exact(&mut count).ok()?;
    let mut entry = [0; IFD_ENTRY_BYTES];
    for _ in 0..u16_from(count) {
        bounded.read_exact(&mut entry).ok()?;
        if u16_from([entry[0], entry[1]]) == ORIENTATION_TAG {
            let value = u16_from([entry[8], entry[9]]);
            return (1..=8).contains(&value).then_some(value as u8);
        }
    }
    None
}

// Sample input: "GIF89a" | width(2, little endian) | height(2, little endian)
fn gif(b: &[u8]) -> Option<(u32, u32)> {
    Some((le16(b, 6)?, le16(b, 8)?))
}

// Sample input: "BM" ... | width(4, little endian, signed) at 18 | height(4) at 22, height may be negative for a top-down bitmap.
fn bmp(b: &[u8]) -> Option<(u32, u32)> {
    let w = le32(b, 18)? as i32;
    let h = le32(b, 22)? as i32;
    Some((w.unsigned_abs(), h.unsigned_abs()))
}

// Sample input: "RIFF" <size:4> "WEBP" then one of "VP8 ", "VP8L" or "VP8X", each carrying the size differently.
fn webp(b: &[u8]) -> Option<(u32, u32)> {
    match b.get(12..16)? {
        b"VP8 " => {
            // The lossy frame header: a 3-byte start code, then 14-bit width and height.
            let w = le16(b, 26)? & 0x3FFF;
            let h = le16(b, 28)? & 0x3FFF;
            Some((w, h))
        }
        b"VP8L" => {
            // Lossless packs both as 14-bit values across four bytes after a one-byte signature.
            let bits = le32(b, 21)?;
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8X" => {
            // The extended header stores each dimension minus one as three little-endian bytes.
            let w =
                u32::from(*b.get(24)?) | u32::from(*b.get(25)?) << 8 | u32::from(*b.get(26)?) << 16;
            let h =
                u32::from(*b.get(27)?) | u32::from(*b.get(28)?) << 8 | u32::from(*b.get(29)?) << 16;
            Some((w + 1, h + 1))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "imagesize_tests.rs"]
mod tests;
