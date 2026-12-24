//! One picture's pixels at its own size, inside a pixel cap: run in the preview worker for a document's files, and here for the figure helper's own SVG.
use crate::g2::quick_look_overlay::{
    decode::decode_picture,
    jail::art::{MAX_EDGE, MAX_HELD_BYTES},
    jail::wire::MAX_FRAMES,
    photo_frames::{each_frame, resized_bgra},
};
use flea::ui_logic_preview_core::pixels::{
    svg_within_byte_bound, MAX_RASTER_EDGE, MAX_RASTER_PIXELS, MAX_SOURCE_PIXELS,
};
use gpui::{ImageFormat, RenderImage, SvgRenderer};
use image::{DynamicImage, ImageDecoder};
use std::{io::Cursor, sync::Arc};

/// A drawn picture and its natural size in logical pixels.
pub type Drawn = (Arc<RenderImage>, (f32, f32));

/// The most pixels a still picture is held at; a larger one is reduced to it and keeps its natural size.
pub const STILL_PIXELS: u32 = MAX_RASTER_PIXELS as u32;

const TIFF_MAX_PIXELS: u64 = 16 * 1024 * 1024;
const TIFF_MAX_DECODED: u64 = 128 * 1024 * 1024;

/// The format a picture's first bytes name.
pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    if starts(b"\x89PNG") {
        Some(ImageFormat::Png)
    } else if starts(b"\xff\xd8") {
        Some(ImageFormat::Jpeg)
    } else if starts(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::Webp)
    } else if starts(b"BM") {
        Some(ImageFormat::Bmp)
    } else if flea::tiffbudget::is_tiff(bytes) {
        Some(ImageFormat::Tiff)
    } else if starts(b"\0\0\x01\0") {
        Some(ImageFormat::Ico)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
        head.contains("<svg").then_some(ImageFormat::Svg)
    }
}

/// The picture in `bytes`, a still held at no more than `pixels`; None when it is not one this draws, or its header asks for more than any cap.
pub fn draw(bytes: &[u8], scale: f32, pixels: u32, svg: &SvgRenderer) -> Option<Drawn> {
    let format = match sniff(bytes)? {
        ImageFormat::Svg => return vector(bytes, scale, pixels, svg),
        ImageFormat::Tiff => {
            let source = decode_picture(bytes, TIFF_MAX_PIXELS, TIFF_MAX_DECODED).ok()?;
            return Some(held(source, pixels));
        }
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::Webp => image::ImageFormat::WebP,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        _ => image::ImageFormat::Ico,
    };
    let mut decoder = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .ok()?;
    // The header alone says how large the decode is, so a bomb is refused before a pixel of it exists.
    let size = decoder.dimensions();
    if u64::from(size.0) * u64::from(size.1) > MAX_SOURCE_PIXELS {
        return None;
    }
    if let Some(moving) = animation(bytes, format, size) {
        return Some(moving);
    }
    let orientation = decoder.orientation().ok()?;
    let mut source = DynamicImage::from_decoder(decoder).ok()?;
    source.apply_orientation(orientation);
    Some(held(source, pixels))
}

fn held(source: DynamicImage, pixels: u32) -> Drawn {
    let source = source.into_rgba8();
    let (w, h) = source.dimensions();
    let drawn = resized_bgra(source, inside((w, h), pixels));
    let image = RenderImage::new(vec![image::Frame::new(drawn)]);
    (Arc::new(image), (w as f32, h as f32))
}

// `size` reduced, never enlarged, until both its sides and its area are inside their caps.
fn inside((w, h): (u32, u32), pixels: u32) -> (u32, u32) {
    let (fw, fh) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let edge = f64::from(MAX_EDGE);
    let fit = (edge / fw)
        .min(edge / fh)
        .min((f64::from(pixels) / (fw * fh)).sqrt());
    if fit >= 1. {
        return (w, h);
    }
    let side = |value: f64| ((value * fit).floor() as u32).max(1);
    (side(fw), side(fh))
}

// An animated GIF or WebP at its own size; past the held cap or the frames one answer carries it stands still on its first frame. None for a still picture.
fn animation(bytes: &[u8], format: image::ImageFormat, size: (u32, u32)) -> Option<Drawn> {
    // An animation is never reduced, so one whose frames alone pass the still cap is drawn as a still.
    if inside(size, STILL_PIXELS) != size {
        return None;
    }
    let (mut frames, mut held) = (Vec::new(), 0u64);
    let mut whole = true;
    let read = each_frame(Cursor::new(bytes), format, size, &|| true, &mut |frame| {
        held += frame.buffer().as_raw().len() as u64;
        whole = frames.is_empty() || (held <= MAX_HELD_BYTES && frames.len() < MAX_FRAMES);
        if whole {
            frames.push(frame);
        }
        whole
    });
    if !whole {
        frames.truncate(1);
    } else if read != Ok(true) {
        return None;
    }
    let natural = (size.0 as f32, size.1 as f32);
    (!frames.is_empty()).then(|| (Arc::new(RenderImage::new(frames)), natural))
}

fn vector(bytes: &[u8], scale: f32, pixels: u32, svg: &SvgRenderer) -> Option<Drawn> {
    if !svg_within_byte_bound(bytes.len() as u64) {
        return None;
    }
    // GPUI rasterises an SVG at SMOOTH_SVG_SCALE_FACTOR times the asked scale.
    let wanted = scale * gpui::SMOOTH_SVG_SCALE_FACTOR;
    let mut fit = 1.;
    if let Some((w, h, _)) = flea::imagesvg::svg(bytes) {
        let (w, h) = (
            f64::from(w) * f64::from(wanted),
            f64::from(h) * f64::from(wanted),
        );
        let edge = f64::from(MAX_RASTER_EDGE);
        fit = (edge / w)
            .min(edge / h)
            .min((f64::from(pixels) / (w * h)).sqrt())
            .min(1.) as f32;
    }
    let parsed = svg.parse_svg_untrusted(bytes).ok()?;
    let image = svg.render_parsed(&parsed, scale * fit).ok()?;
    let size = image.size(0);
    let (w, h) = (i32::from(size.width), i32::from(size.height));
    // A root the header reader did not follow is judged by what it drew.
    if w as u64 * h as u64 > MAX_RASTER_PIXELS {
        return None;
    }
    let natural = |side: i32| (side as f32 / (wanted * fit)).round();
    Some((image, (natural(w), natural(h))))
}

#[cfg(test)]
#[path = "drawn_tests.rs"]
mod tests;
