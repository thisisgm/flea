// Preview metadata is read for the one row a client requested.
use super::archive::Formats;
use super::archivelist::Entry;
use super::imagesize;
use super::linecount::count_lines_from;
use super::mediaprobe;
use super::opsreq::OpMsg;
use super::owner;
use super::rawembed::{self, is_raw_name, RawFacts};
use super::rawpreview::{self, Extracted};
use super::rawtiff;
use super::regfile::{open_if_regular_with_meta, open_regular};
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;

// A JPEG's Exif APP1 follows its first segment or two, so the photo facts never read past this.
pub(crate) const JPEG_EXIF_READ: u64 = 65_536;

pub struct Meta {
    pub width: u32,
    pub height: u32,
    // EXIF orientation 1 to 8 from the same header read, 1 for anything that names none; 5 to 8 swap the sides.
    pub orientation: u8,
    // Image descriptors in a GIF, counted without decoding; 0 for any other file, a malformed GIF or one past the walk.
    pub frames: u32,
    // Milliseconds, and the sample rate in hertz; both zero for anything that is not media.
    pub duration_ms: u64,
    pub sample_rate: u32,
    // How many entries an archive holds and how big they are unpacked, both exact; zero otherwise.
    pub entries: usize,
    pub unpacked: u64,
    // The first few entry names, which is what the tile lists above its "+ N more" line.
    pub names: Vec<Entry>,
    // A failed archive listing needs its own flag because zero entries can be a valid answer.
    pub archive_failed: bool,
    pub lines: u64,
    // True when the line count stopped at the budget rather than at the end of the file.
    pub lines_partial: bool,
    // An unreadable file needs its own flag because zero lines can be a valid answer.
    pub lines_failed: bool,
    pub target: String,
    pub target_is_dir: bool,
    // The owning user's login name, or empty when no local account has that uid; see owner.rs.
    pub owner: String,
    // The copy of a camera RAW's embedded JPEG that Quick Look draws, with its pixels; None for any other file and for a RAW holding none.
    pub raw: Option<Extracted>,
    // The camera, lens and exposure facts of a RAW; all absent for everything else.
    pub photo: RawFacts,
}

impl Meta {
    fn empty() -> Meta {
        Meta {
            width: 0,
            height: 0,
            orientation: 1,
            frames: 0,
            duration_ms: 0,
            sample_rate: 0,
            entries: 0,
            unpacked: 0,
            names: Vec::new(),
            archive_failed: false,
            lines: 0,
            lines_partial: false,
            lines_failed: false,
            target: String::new(),
            target_is_dir: false,
            owner: String::new(),
            raw: None,
            photo: RawFacts::default(),
        }
    }
}

// The client supplies text and media hints, so only a row that needs duration starts a probe.
#[cfg(test)]
pub fn read(path: &Path, text: bool, media: bool, archive: Option<&Formats>) -> Meta {
    read_in(path, text, media, archive, &rawpreview::cache_dir())
}

pub(super) fn read_with_progress(
    path: &Path,
    text: bool,
    media: bool,
    archive: Option<&Formats>,
    progress: &mut dyn FnMut() -> bool,
) -> Meta {
    read_in_with(
        path,
        text,
        media,
        archive,
        &rawpreview::cache_dir(),
        progress,
    )
}

// A camera RAW's copy goes in raw_dir, which a test points at its sandbox instead of the user's cache.
#[cfg(test)]
pub(crate) fn read_in(
    path: &Path,
    text: bool,
    media: bool,
    archive: Option<&Formats>,
    raw_dir: &Path,
) -> Meta {
    read_in_with(path, text, media, archive, raw_dir, &mut || true)
}

fn read_in_with(
    path: &Path,
    text: bool,
    media: bool,
    archive: Option<&Formats>,
    raw_dir: &Path,
    progress: &mut dyn FnMut() -> bool,
) -> Meta {
    let mut m = Meta::empty();
    m.owner = owner::of(path);
    m.photo = photo(path, false);
    if let Ok(link) = std::fs::read_link(path) {
        m.target = link.to_string_lossy().to_string();
        m.target_is_dir = path.metadata().map(|t| t.is_dir()).unwrap_or(false);
    }
    // One open serves image header detection, GIF frame counting, zip central directory, and text line counting.
    let mut opened = open_regular(path);
    let mut head = Vec::new();
    let mut moved = false;
    if let Some(ref mut file) = opened {
        if (&mut *file)
            .take(imagesize::PROBE as u64)
            .read_to_end(&mut head)
            .is_err()
        {
            moved = true;
            head.clear();
        }
        let _ = progress();
        if let Some((image, frames)) =
            super::imageformats::header_from(path, file, &head, &mut moved)
        {
            m.width = image.width;
            m.height = image.height;
            m.orientation = image.orientation;
            m.frames = frames;
        }
    }
    if is_raw_name(&path.to_string_lossy()) {
        m.raw = rawpreview::ensure_in(raw_dir, path);
    }
    if let Some(formats) = archive {
        let listed = archive::list(path, formats, opened.as_mut(), &head, &mut moved, progress);
        m.entries = listed.entries;
        m.unpacked = listed.unpacked;
        m.names = listed.names;
        m.archive_failed = listed.failed;
    }
    if media {
        let probed = mediaprobe::probe(path);
        m.duration_ms = probed.duration_ms;
        m.sample_rate = probed.sample_rate;
        // A still image already answered above; only a video's own container fills these in.
        if m.width == 0 {
            m.width = probed.width;
            m.height = probed.height;
        }
    }
    // A recognized image never needs a line count, regardless of the client's hint.
    if text && m.width == 0 {
        match opened {
            Some(mut file) => {
                if moved && file.seek(SeekFrom::Start(0)).is_err() {
                    m.lines_failed = true;
                } else {
                    let counted = count_lines_from(file, if moved { &[] } else { &head });
                    m.lines = counted.lines;
                    m.lines_partial = counted.partial;
                    m.lines_failed = counted.failed;
                }
            }
            None => m.lines_failed = true,
        }
    }
    m
}

// The photo facts of a camera file: a RAW through the RAW walk, and a JPEG (only when jpeg is set) through its first Exif APP1 and the same reader.
pub fn photo(path: &Path, jpeg: bool) -> RawFacts {
    let name = path.to_string_lossy();
    if rawembed::is_raw_name(&name) {
        return rawembed::inspect(path)
            .map(|(_, facts)| facts)
            .unwrap_or_default();
    }
    let lower = name.to_ascii_lowercase();
    if !jpeg || !(lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
        return RawFacts::default();
    }
    let mut head = Vec::new();
    let Some(file) = open_regular(path) else {
        return RawFacts::default();
    };
    if file.take(JPEG_EXIF_READ).read_to_end(&mut head).is_err() {
        return RawFacts::default();
    }
    exif_segment(&head)
        .map(|tiff| rawtiff::facts_from_slice(tiff, false))
        .unwrap_or_default()
}

/// Verified regular-file photo/dimension probe: O_NOFOLLOW + (dev, ino) match, never traverses symlinks or blocks on FIFOs.
pub(crate) fn photo_verified(path: &Path, expected: (u64, u64), jpeg: bool) -> RawFacts {
    use flea::ui_logic_preview_core::pixels::{is_dxf_name, is_host_decoded};

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let synthetic = ext.as_deref().map(|e| format!("a.{e}")).unwrap_or_default();
    if rawembed::is_raw_name(&synthetic) {
        return rawembed::inspect_verified(path, expected)
            .map(|(_, facts)| facts)
            .unwrap_or_default();
    }
    let is_jpeg = jpeg && matches!(ext.as_deref(), Some("jpg" | "jpeg"));
    let is_image = is_jpeg
        || is_host_decoded(&synthetic)
        || matches!(
            ext.as_deref(),
            Some("png" | "gif" | "webp" | "bmp" | "qoi" | "jxl")
        );
    if is_dxf_name(&synthetic) || !is_image {
        return RawFacts::default();
    }
    let Ok((mut file, meta)) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW) else {
        return RawFacts::default();
    };
    if (meta.dev(), meta.ino()) != expected {
        return RawFacts::default();
    }
    let limit = if is_jpeg {
        JPEG_EXIF_READ
    } else {
        imagesize::PROBE as u64
    };
    let mut head = Vec::new();
    if (&mut file).take(limit).read_to_end(&mut head).is_err() {
        return RawFacts::default();
    }
    let mut facts = if is_jpeg {
        exif_segment(&head)
            .map(|tiff| rawtiff::facts_from_slice(tiff, false))
            .unwrap_or_default()
    } else {
        RawFacts::default()
    };
    let initial = &head[..head.len().min(imagesize::PROBE)];
    let dimensions = imagesize::from_header(initial).or_else(|| {
        let mut moved = head.len() > imagesize::PROBE;
        super::imageformats::header_from(path, &mut file, initial, &mut moved)
            .map(|(header, _)| (header.width, header.height))
    });
    if let Some((width, height)) = dimensions
        && width > 0
        && height > 0
    {
        facts.width = Some(width);
        facts.height = Some(height);
    }
    facts
}

// Sample input: FF D8 | FF E0 len(2) JFIF... | FF E1 len(2) "Exif\0\0" TIFF...; answers the TIFF, cut at the end of the bytes in hand.
fn exif_segment(b: &[u8]) -> Option<&[u8]> {
    let mut at = 2;
    while b.starts_with(&[0xFF, 0xD8]) && b.get(at) == Some(&0xFF) {
        let marker = *b.get(at + 1)?;
        // Fill bytes and the markers that carry no length step by less than a segment.
        if marker == 0xFF || marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            at += if marker == 0xFF { 1 } else { 2 };
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let len = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
        if len < 2 {
            return None;
        }
        let body = b.get(at + 4..(at + 2 + len).min(b.len()))?;
        if marker == 0xE1
            && let Some(tiff) = body.strip_prefix(b"Exif\0\0")
        {
            return Some(tiff);
        }
        at += 2 + len;
    }
    None
}

// Sample output: {"make":"Canon","model":"Canon EOS R6","exp":[1,250],"fnum":[28,10],"iso":400,"focal":[35,1],"taken":"2026:09:12 18:31:00","w":6000,"h":4000}; null when the file names none of them.
pub fn photo_json(f: &RawFacts) -> String {
    let text =
        |key: &str, v: &Option<String>| v.as_ref().map(|s| format!(r#""{}":"{}""#, key, escape(s)));
    let ratio =
        |key: &str, v: Option<(u32, u32)>| v.map(|(n, d)| format!(r#""{}":[{},{}]"#, key, n, d));
    let fields: Vec<String> = [
        text("make", &f.make),
        text("model", &f.model),
        text("lens", &f.lens),
        ratio("exp", f.exposure),
        ratio("fnum", f.f_number),
        f.iso.map(|v| format!(r#""iso":{}"#, v)),
        ratio("focal", f.focal_mm),
        text("taken", &f.taken),
        f.width
            .zip(f.height)
            .map(|(w, h)| format!(r#""w":{},"h":{}"#, w, h)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if fields.is_empty() {
        "null".to_string()
    } else {
        format!("{{{}}}", fields.join(","))
    }
}

// Sample output: {"t":"meta","row":4,"w":0,"h":0,"orient":1,"ms":0,"rate":0,"entries":214,"unpacked":3400,"afailed":false,"names":[{"n":"ui","d":true}],"lines":0,"partial":false,"lfailed":false,"frames":0,"photo":null,"target":"","targetdir":false,"raw":null,"owner":"gm"}
pub fn meta_line(row: usize, m: &Meta) -> String {
    let names: Vec<String> = m
        .names
        .iter()
        .map(|e| format!(r#"{{"n":"{}","d":{}}}"#, escape(&e.name), e.is_dir))
        .collect();
    format!(
        r#"{{"t":"meta","row":{},"w":{},"h":{},"orient":{},"ms":{},"rate":{},"entries":{},"unpacked":{},"afailed":{},"names":[{}],"lines":{},"partial":{},"lfailed":{},"frames":{},"photo":{},"target":"{}","targetdir":{},"raw":{},"owner":"{}"}}"#,
        row,
        m.width,
        m.height,
        m.orientation,
        m.duration_ms,
        m.sample_rate,
        m.entries,
        m.unpacked,
        m.archive_failed,
        names.join(","),
        m.lines,
        m.lines_partial,
        m.lines_failed,
        m.frames,
        photo_json(&m.photo),
        escape(&m.target),
        m.target_is_dir,
        raw_json(&m.raw),
        escape(&m.owner)
    )
}

// Sample output: {"file":"/home/gm/.cache/flea/raw/b98fa4.jpg","w":1620,"h":1080,"orient":1}, or null.
fn raw_json(raw: &Option<Extracted>) -> String {
    match raw {
        Some(e) => format!(
            r#"{{"file":"{}","w":{},"h":{},"orient":{}}}"#,
            escape(&e.file.exact_text()),
            e.width,
            e.height,
            e.orientation
        ),
        None => "null".to_string(),
    }
}

// The caller token identifies the exact request even when a new listing reuses the row index.
pub fn meta_reply(row: usize, meta: &Meta, token: usize) -> String {
    let mut line = meta_line(row, meta);
    line.pop();
    line.push_str(&format!(",\"token\":{}}}", token));
    line
}

pub(super) use worker::{bounded, resolve_key, Job, ProbeKey, Workers};
#[path = "metareq_archive.rs"]
mod archive;
#[path = "metareq_worker.rs"]
mod worker;

#[cfg(test)]
#[path = "metareq_photo_tests.rs"]
mod photo_tests;

#[cfg(test)]
#[path = "metareq_tests.rs"]
mod tests;
