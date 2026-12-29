use super::{MAX_PNG_BYTES, PNG_SIGNATURE, SET_SUFFIX};
use crate::backend::fontinfo::render::Batch;
use crate::backend::regfile::{open_if_regular_with_meta, RegularFile};
use flea::ui_logic_doc_preview::font::CODE_CELLS;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_PIXELS: u64 = 2 * 1024 * 1024;

pub(super) fn specimen_dir(root: &Path, key: &str, count: usize) -> PathBuf {
    root.join(format!("{key}-{count}{SET_SUFFIX}"))
}

pub(super) fn samples(dir: &Path, count: usize) -> Vec<PathBuf> {
    (0..count).map(|i| dir.join(format!("{i}.png"))).collect()
}

fn open(path: &Path) -> Option<(RegularFile, u64)> {
    let (file, meta) = open_if_regular_with_meta(path, libc::O_NOFOLLOW).ok()?;
    let size = meta.len();
    (8..=MAX_PNG_BYTES).contains(&size).then_some((file, size))
}

pub(in crate::backend::fontinfo) fn is_png(path: &Path) -> bool {
    let Some((mut file, _)) = open(path) else {
        return false;
    };
    let mut magic = [0; 8];
    file.read_exact(&mut magic).is_ok() && magic == PNG_SIGNATURE
}

pub(super) fn native_set(files: &[PathBuf], batch: Batch) -> bool {
    files.iter().enumerate().all(|(i, path)| {
        let rows = if batch.packed(i) {
            CODE_CELLS as u32
        } else {
            1
        };
        native_png(path, rows)
    })
}

fn native_png(path: &Path, rows: u32) -> bool {
    let Some((file, size)) = open(path) else {
        return false;
    };
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(size + 1).read_to_end(&mut bytes).is_ok()
        && bytes.len() as u64 == size
        && check_native_png(&bytes).is_some_and(|height| height % rows == 0)
}

// The native encoder writes a static RGBA image: IHDR, consecutive IDAT chunks, and IEND.
// Check compressed bytes and framing here; pixel decoding stays outside the backend.
pub(super) fn check_native_png(bytes: &[u8]) -> Option<u32> {
    let (kind, header, mut rest) = chunk(bytes.strip_prefix(&PNG_SIGNATURE)?)?;
    let [w0, w1, w2, w3, h0, h1, h2, h3, 8, 6, 0, 0, 0] = header else {
        return None;
    };
    let width = u32::from_be_bytes([*w0, *w1, *w2, *w3]);
    let height = u32::from_be_bytes([*h0, *h1, *h2, *h3]);
    if kind != b"IHDR"
        || width > 8192
        || height > 1400
        || !(1..=MAX_PIXELS).contains(&(u64::from(width) * u64::from(height)))
    {
        return None;
    }
    let mut body = 0;
    loop {
        let (kind, data, tail) = chunk(rest)?;
        match kind {
            b"IDAT" => body += data.len(),
            // A zlib stream needs a header, a DEFLATE block and an Adler-32 trailer.
            b"IEND" => return (data.is_empty() && tail.is_empty() && body >= 8).then_some(height),
            _ => return None,
        }
        rest = tail;
    }
}

fn chunk(bytes: &[u8]) -> Option<(&[u8; 4], &[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    let typed_len = 4usize.checked_add(u32::from_be_bytes(*length) as usize)?;
    let (typed, rest) = rest.split_at_checked(typed_len)?;
    let (crc, tail) = rest.split_first_chunk::<4>()?;
    let (kind, data) = typed.split_first_chunk::<4>()?;
    (flea::inflate::crc32(typed) == u32::from_be_bytes(*crc)).then_some((kind, data, tail))
}
