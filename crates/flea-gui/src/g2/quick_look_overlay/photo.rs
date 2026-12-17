//! Scaled photo decoding, run in the preview worker (`jail`): PNG reducers, libjpeg-turbo DCT scaling, animations, the image crate otherwise.
pub(crate) use flea::backend::imagesize;
pub(super) use flea::backend::regfile;
use gpui::RenderImage;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

// What a decode inside the worker names its file: the worker never learns the real path.
const INPUT: &str = "/input";

#[cfg(test)]
pub(super) fn decode(
    path: &Path,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, ()> {
    let file = regfile::open_regular(path).ok_or(())?;
    let image = decode_file(file.into_inner(), target, current);
    if image.is_ok() {
        crate::preview_quality::reuse::decoded(path);
    }
    image
}

/// The first picture of an open photo at `target`.
pub(crate) fn decode_file(
    mut file: File,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, ()> {
    let (w, h) = target;
    if w == 0 || h == 0 || flea::ui_logic_preview_core::pixels::bounded_raster(w, h) != target {
        return Err(());
    }
    // A renamed SVG must not bypass the bounded vector parser by reaching a raster decoder.
    let format = sniff(&mut file)?;
    if format == image::ImageFormat::Png {
        return super::photo_png_first::decode(file, target, current);
    }
    // PNG/JPEG bound decode memory; animations and rare-codec fallbacks retain their source buffers.
    if let Some(animation) = animation(&mut file, format, target, current)? {
        return Ok(animation);
    }
    if format == image::ImageFormat::Jpeg {
        let mut bytes = Vec::new();
        (&mut file)
            .take(flea::ui_logic_preview_core::pixels::MAX_PICTURE_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|_| ())?;
        if let Ok(image) = super::jail::turbo::first(&bytes, target) {
            return Ok(image);
        }
        // A box without libjpeg-turbo, or a JPEG it refuses, still draws through the image crate.
        file.seek(SeekFrom::Start(0)).map_err(|_| ())?;
    }
    super::photo_frames::static_image(Path::new(INPUT), file, format, target, current)
}

/// True when the file's own bytes say PNG, whatever its name.
pub(crate) fn is_png(path: &Path) -> bool {
    let mut magic = [0; 8];
    regfile::open_regular(path).is_some_and(|mut file| file.read_exact(&mut magic).is_ok())
        && image::guess_format(&magic).is_ok_and(|format| format == image::ImageFormat::Png)
}

/// True when the file's leading bytes match an image format `sharp_file` can decode.
pub(crate) fn can_sharp_decode(path: &Path) -> bool {
    let exact = path
        .to_str()
        .map_or(std::borrow::Cow::Borrowed(path), flea::bytename::text_path);
    let Some(mut file) = regfile::open_regular(&exact) else {
        return false;
    };
    read_magic(&mut file).is_some_and(|format| format.reading_enabled())
}

/// Full detail replaces the first scaled picture on the existing background executor.
#[cfg(test)]
pub(crate) fn decode_sharp(
    path: &Path,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, ()> {
    if !current() {
        return Err(());
    }
    let file = regfile::open_regular(path).ok_or(())?;
    let image = sharp_file(file.into_inner(), target, current);
    if image.is_ok() {
        crate::preview_quality::reuse::decoded(path);
    }
    image
}

/// An open photo at full detail, held at `target`.
pub(crate) fn sharp_file(
    file: File,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
) -> Result<Arc<RenderImage>, ()> {
    sharp(file, target, current, false)
}

pub(super) fn prefetch_file(file: File, target: (u32, u32)) -> Result<Arc<RenderImage>, ()> {
    sharp(file, target, &|| true, true)
}

fn sharp(
    mut file: File,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
    still_only: bool,
) -> Result<Arc<RenderImage>, ()> {
    if target.0 == 0
        || target.1 == 0
        || flea::ui_logic_preview_core::pixels::bounded_raster(target.0, target.1) != target
    {
        return Err(());
    }
    let format = sniff(&mut file)?;
    if format == image::ImageFormat::Png {
        return super::photo_png::decode(file, target, current, still_only);
    }
    // Check the opened file itself so names and concurrent replacements cannot admit an animation.
    if still_only && matches!(format, image::ImageFormat::Gif | image::ImageFormat::WebP) {
        return Err(());
    }
    if let Some(animation) = animation(&mut file, format, target, current)? {
        return Ok(animation);
    }
    if !current() {
        return Err(());
    }
    super::photo_frames::static_image(Path::new(INPUT), file, format, target, current)
}

/// Whether `sharp_file` would draw exactly what `decode_file` drew: every kind but PNG and JPEG takes the same path in both.
pub(crate) fn sharp_matches_first(file: &mut File) -> bool {
    sniff(file)
        .is_ok_and(|format| !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg))
}

/// GIF or WebP by the file's own bytes, the two kinds that may animate, with the file put back at its start.
pub(crate) fn animation_format(file: &mut File) -> Option<image::ImageFormat> {
    sniff(file)
        .ok()
        .filter(|format| matches!(format, image::ImageFormat::Gif | image::ImageFormat::WebP))
}

// The format from the file's own first bytes, with the file put back at its start.
fn sniff(file: &mut File) -> Result<image::ImageFormat, ()> {
    let format = read_magic(file).ok_or(())?;
    file.seek(SeekFrom::Start(0)).map_err(|_| ())?;
    Ok(format)
}

fn read_magic(reader: &mut impl Read) -> Option<image::ImageFormat> {
    let mut magic = [0u8; 32];
    let mut read = 0;
    while read < magic.len() {
        match reader.read(&mut magic[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    if flea::tiffbudget::is_tiff(&magic[..read]) {
        Some(image::ImageFormat::Tiff)
    } else {
        image::guess_format(&magic[..read]).ok()
    }
}

// An animated GIF or WebP's frames, or None for a still one, with the file put back at its start.
fn animation(
    file: &mut File,
    format: image::ImageFormat,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
) -> Result<Option<Arc<RenderImage>>, ()> {
    if !matches!(format, image::ImageFormat::Gif | image::ImageFormat::WebP) {
        return Ok(None);
    }
    let frames =
        super::photo_frames::animated(file.try_clone().map_err(|_| ())?, format, target, current)?;
    file.seek(SeekFrom::Start(0)).map_err(|_| ())?;
    Ok(frames)
}
