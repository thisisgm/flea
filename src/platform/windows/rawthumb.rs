//! Windows thumbnail raw-pak helper matching `rawthumb`.
use std::fs::Metadata;
use std::path::{Path, PathBuf};

pub const MAX_DIM: u32 = 1024;
pub const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;

pub fn pack_bgra_and_png(w: u32, h: u32, bgra: &[u8], png: &[u8]) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || png.len() > MAX_PNG_BYTES {
        return None;
    }
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bgra.len() != expected {
        return None;
    }
    let mut out = Vec::with_capacity(16 + bgra.len() + png.len());
    out.extend_from_slice(b"FPAK");
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(bgra);
    out.extend_from_slice(png);
    Some(out)
}

pub fn unpack_pak(bytes: &[u8]) -> Option<(u32, u32, &[u8], &[u8])> {
    if bytes.len() < 16 || &bytes[..4] != b"FPAK" {
        return None;
    }
    let w = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let png_len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
    let bgra_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bytes.len() != 16 + bgra_len + png_len {
        return None;
    }
    Some((w, h, &bytes[16..16 + bgra_len], &bytes[16 + bgra_len..]))
}

pub fn read_pak_file(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

pub fn exclusive_pak_temp() -> Option<PathBuf> {
    let dir = crate::userfile::cache_home().join("flea-pak");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join(format!("pak-{}.tmp", std::process::id())))
}

pub fn reclaim_pressure() {}

pub fn publish_raw(_final_png: &Path, _meta: &Metadata, _w: u32, _h: u32, _bgra: &[u8]) {}

pub fn take_raw(_png_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    None
}
