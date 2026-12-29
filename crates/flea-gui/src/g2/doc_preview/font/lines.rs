//! Read the helper's completed PNGs off the UI thread. Check each header against
//! the sheet's remaining pixel budget before allocating a frame.
use super::{Decoded, FontView};
use flea::ui_logic_doc_preview::font;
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

pub(super) enum Batch {
    Sheet,
    Code,
}

pub(super) fn decode(
    files: Vec<String>,
    batch: Batch,
    cx: &Context<FontView>,
) -> Task<Option<Vec<Decoded>>> {
    cx.background_executor().spawn(async move {
        let mut left = MAX_PIXELS;
        files
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let image = line(file, &mut left)?;
                if matches!(batch, Batch::Code) || i == font::SPECIMEN_LINES {
                    snippets(image)
                } else {
                    Some(image)
                }
            })
            .collect()
    })
}

// Store the three layouts as frames so a resize only changes the atlas frame
// we paint. Trim each snippet as a block to preserve indentation.
fn snippets((image, (width, height)): Decoded) -> Option<Decoded> {
    if !height.is_multiple_of(font::CODE_CELLS as u32) {
        return None;
    }
    let cell = height / font::CODE_CELLS as u32;
    let pixels = Arc::into_inner(image)?.into_bgra()?;
    let mut source = image::RgbaImage::from_raw(width, height, pixels)?;
    let mut frames = Vec::with_capacity(font::CODE_ROWS.len());
    let mut top = 0;
    for rows in font::CODE_ROWS {
        let h = cell * rows as u32;
        let right = source
            .rows()
            .skip(top as usize)
            .take(h as usize)
            .filter_map(|mut row| row.rposition(|p| p[3] != 0))
            .max()? as u32
            + 1;
        let block = image::imageops::crop(&mut source, 0, top, right, h).to_image();
        frames.push(image::Frame::new(block));
        top += h;
    }
    Some((Arc::new(RenderImage::new(frames)), (width, height)))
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

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
