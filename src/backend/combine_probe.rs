// Fast header probing, MIFF step flags, and stage sizing for combine.
use crate::backend::{archivework::Work, printconvert, printtool, regfile};
use flea::ui_logic_print_convert::composition::{scale_argv, Layout, Settings, Spacing};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const COMPRESSED_MIFF_FACTOR: u64 = 12;
const UNCOMPRESSED_MIFF_FACTOR: u64 = 2;

// -ping reads headers without decoding pixels, so 256 photos stay well inside the 2 GiB jail.
pub(crate) fn identify_argv(inputs: &[PathBuf]) -> Vec<String> {
    let mut identify: Vec<String> = vec!["magick".into()];
    identify.extend(printconvert::MAGICK_LITERAL.map(String::from));
    identify.push("-ping".into());
    for input in inputs {
        identify.extend(["-read".into(), printconvert::magick_first_frame(input)]);
    }
    identify.extend([
        "-format".into(),
        "%w %h %[orientation] %z %m\n".into(),
        "info:".into(),
    ]);
    identify
}

fn swaps_axes(orientation: &str) -> bool {
    matches!(
        orientation,
        "LeftTop" | "RightTop" | "RightBottom" | "LeftBottom"
    )
}

// ImageMagick -ping skips WebP RIFF EXIF chunks, so check the VP8X EXIF flag before falling back.
fn webp_has_exif(path: &Path) -> bool {
    let Some(mut f) = regfile::open_regular(path) else {
        return false;
    };
    let mut head = [0u8; 21];
    f.read_exact(&mut head).is_ok()
        && &head[0..4] == b"RIFF"
        && &head[8..12] == b"WEBP"
        && &head[12..16] == b"VP8X"
        && (head[20] & 0x08) != 0
}

// Formats whose -ping size and orientation match a full read; RAW, JPEG XL and the rest are read whole.
pub(crate) fn ping_is_exact(format: &str, orientation: &str, path: &Path) -> bool {
    match format {
        "JPEG" | "PNG" | "GIF" | "BMP" | "BMP3" | "TIFF" | "HEIC" | "AVIF" => true,
        "WEBP" => orientation != "Undefined" || !webp_has_exif(path),
        _ => false,
    }
}

fn single_oriented_size(
    input: &Path,
    work: &mut Work,
    cancel: &AtomicBool,
) -> Result<(u32, u32), String> {
    let mut argv = vec!["magick".into()];
    argv.extend(printconvert::MAGICK_LITERAL.map(String::from));
    argv.extend([
        "-read".into(),
        printconvert::magick_first_frame(input),
        "-auto-orient".into(),
        "-format".into(),
        "%w %h\n".into(),
        "info:".into(),
    ]);
    let info = printtool::boxed(argv, work, cancel)?;
    let mut words = info
        .lines()
        .next()
        .ok_or_else(|| "The image dimensions could not be used.".to_string())?
        .split_whitespace();
    let size = words
        .next()
        .and_then(|w| w.parse().ok())
        .zip(words.next().and_then(|h| h.parse().ok()));
    size.filter(|_| words.next().is_none())
        .ok_or_else(|| "The image dimensions could not be used.".to_string())
}

pub(crate) fn probe_inputs(
    inputs: &[PathBuf],
    work: &mut Work,
    cancel: &AtomicBool,
) -> Result<Vec<(u32, u32, u8)>, String> {
    let info = printtool::boxed(identify_argv(inputs), work, cancel)?;
    // magick -ping -format "%w %h %[orientation] %z %m\n" info: sample: 800 600 RightTop 8 JPEG
    let mut out = Vec::with_capacity(inputs.len());
    for (idx, line) in info.lines().enumerate() {
        let mut words = line.split_whitespace();
        let (Some(w), Some(h), Some(orient), Some(depth), Some(fmt)) = (
            words.next().and_then(|s| s.parse::<u32>().ok()),
            words.next().and_then(|s| s.parse::<u32>().ok()),
            words.next(),
            words.next().and_then(|s| s.parse::<u8>().ok()),
            words.next(),
        ) else {
            return Err("The image dimensions could not be used.".into());
        };
        if words.next().is_some() || idx >= inputs.len() {
            return Err("The image dimensions could not be used.".into());
        }
        let (w, h) = if !ping_is_exact(fmt, orient, &inputs[idx]) {
            single_oriented_size(&inputs[idx], work, cancel)?
        } else if swaps_axes(orient) {
            (h, w)
        } else {
            (w, h)
        };
        out.push((w, h, depth));
    }
    if out.len() != inputs.len() {
        return Err("The image dimensions could not be used.".into());
    }
    Ok(out)
}

// Match PNG intermediate semantics (sRGB, unsigned integers for HDRI builds, no JPEG subsampling, 8-bit rounding) in MIFF.
pub(crate) fn scale_step_argv(
    input: &Path,
    output: &Path,
    size: (u32, u32),
    settings: &Settings,
    first: bool,
    depth: u8,
) -> Vec<String> {
    let mut args = scale_argv(input, output, size, settings, first);
    let Some(dest) = args.pop() else {
        return args;
    };
    args.extend([
        "-colorspace".into(),
        "sRGB".into(),
        "+set".into(),
        "jpeg:sampling-factor".into(),
        "-define".into(),
        "quantum:format=unsigned".into(),
    ]);
    if depth <= 8 {
        args.extend(["-depth".into(), "8".into()]);
    }
    args.push(dest);
    args
}

// Pre-staging estimate for remote mounts: staged inputs + uncompressed MIFF tiles + spaced grid + output.
pub(crate) fn initial_work_need(paths: &[PathBuf], settings: &Settings, cancel: &AtomicBool) -> u64 {
    let mut inputs = 0u64;
    let mut scaled = 0u64;
    for path in paths {
        let len = printtool::size(path, cancel);
        inputs = inputs.saturating_add(len);
        let factor = if matches!(
            printconvert::extension(path).as_str(),
            "bmp" | "ppm" | "pgm" | "pbm" | "pnm" | "tga" | "tif" | "tiff"
        ) {
            UNCOMPRESSED_MIFF_FACTOR
        } else {
            COMPRESSED_MIFF_FACTOR
        };
        scaled = scaled.saturating_add(len.saturating_mul(factor));
    }
    let grid = if settings.layout == Layout::Grid && settings.spacing != Spacing::None {
        scaled
    } else {
        0
    };
    inputs
        .saturating_mul(2)
        .saturating_add(scaled)
        .saturating_add(grid)
}
