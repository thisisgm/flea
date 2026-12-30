//! Read the helper's completed PNGs off the UI thread. Check each header against
//! the sheet's remaining pixel budget before allocating a frame.
use super::{Decoded, FontView};
use flea::ui_logic_doc_preview::font::{MAX_BATCH_PIXELS, MAX_PNG_BYTES as MAX_BYTES};
use gpui::{Context, RenderImage, Task};
use image::{DynamicImage, ImageBuffer};
use std::{
    io::{Cursor, Read},
    sync::Arc,
};

const MAX_PIXELS: u64 = MAX_BATCH_PIXELS as u64;
const MAX_WIDTH: u32 = 8192;
const MAX_HEIGHT: u32 = 2048;

pub(super) fn decode(files: Vec<String>, cx: &Context<FontView>) -> Task<Option<Vec<Decoded>>> {
    cx.background_executor().spawn(async move {
        let mut left = MAX_PIXELS;
        files.iter().map(|file| line(file, &mut left)).collect()
    })
}

fn line(path: &str, left: &mut u64) -> Option<Decoded> {
    let file = crate::g2::doc_preview::open_bounded(path, MAX_BYTES)?;
    read_line(file, left)
}

fn read_line(file: impl Read, left: &mut u64) -> Option<Decoded> {
    // The file can grow after the metadata check, including past a complete PNG.
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }

    let mut input = Cursor::new(bytes);
    let mut decoder = png::Decoder::new_with_limits(
        &mut input,
        png::Limits {
            bytes: MAX_BYTES as usize,
        },
    );
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.ignore_checksums(false);
    let (width, height) = decoder.read_header_info().ok()?.size();
    if width > MAX_WIDTH || height > MAX_HEIGHT {
        return None;
    }
    let remaining = left.checked_sub(u64::from(width) * u64::from(height))?;
    let mut reader = decoder.read_info().ok()?;
    if reader.info().animation_control.is_some() {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let output = reader.next_frame(&mut pixels).ok()?;
    reader.finish().ok()?;
    drop(reader);
    if input.position() != input.get_ref().len() as u64 {
        return None;
    }

    // Native specimens are RGBA8; the legacy helper can also write grayscale or indexed PNGs.
    let decoded = match output.color_type {
        png::ColorType::Grayscale => {
            DynamicImage::ImageLuma8(ImageBuffer::from_raw(width, height, pixels)?)
        }
        png::ColorType::GrayscaleAlpha => {
            DynamicImage::ImageLumaA8(ImageBuffer::from_raw(width, height, pixels)?)
        }
        png::ColorType::Rgb => {
            DynamicImage::ImageRgb8(ImageBuffer::from_raw(width, height, pixels)?)
        }
        png::ColorType::Rgba => {
            DynamicImage::ImageRgba8(ImageBuffer::from_raw(width, height, pixels)?)
        }
        png::ColorType::Indexed => return None,
    };
    let mut bgra = decoded.into_rgba8();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let frame = image::Frame::new(bgra);
    *left = remaining;
    Some((Arc::new(RenderImage::new(vec![frame])), (width, height)))
}

fn bgr_bytes(color: &str) -> [u8; 3] {
    let [r, g, b] = flea::ui_logic_doc_preview::contrast::parse(color)
        .expect("the theme encodes the colors as sRGB")
        .map(|value| (value * 255.).round() as u8);
    [b, g, r]
}

fn recover_coverage(pixels: &mut [[u8; 4]], ground: [u8; 3], ink: [u8; 3]) {
    // An opaque label already blended its ink with the old ground. Project each
    // pixel onto that color segment to recover glyph coverage, including antialiasing.
    let axis: [i32; 3] = std::array::from_fn(|i| i32::from(ink[i]) - i32::from(ground[i]));
    let length = axis.iter().map(|v| v * v).sum::<i32>().max(1);
    for pixel in pixels {
        let projection = pixel[..3]
            .iter()
            .zip(ground)
            .zip(axis)
            .map(|((&channel, ground), axis)| (i32::from(channel) - i32::from(ground)) * axis)
            .sum::<i32>();
        pixel[3] = ((255 * projection.clamp(0, length) + length / 2) / length) as u8;
    }
}

pub(super) fn retint(
    images: &[Decoded],
    source_ink: &str,
    source_ground: &str,
    foreground: &str,
) -> Vec<Decoded> {
    let ink = bgr_bytes(source_ink);
    let ground = bgr_bytes(source_ground);
    let tint = bgr_bytes(foreground);
    images
        .iter()
        .map(|(image, (width, height))| {
            let mut bytes = image.as_bytes(0).expect("decoded specimen frame").to_vec();
            let (pixels, _) = bytes.as_chunks_mut::<4>();
            if pixels.iter().all(|pixel| pixel[3] == 255) {
                recover_coverage(pixels, ground, ink);
            }
            for pixel in pixels {
                pixel[..3].copy_from_slice(&tint);
            }
            let bgra = ImageBuffer::from_raw(*width, *height, bytes).expect("decoded frame size");
            (
                Arc::new(RenderImage::new(vec![image::Frame::new(bgra)])),
                (*width, *height),
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
