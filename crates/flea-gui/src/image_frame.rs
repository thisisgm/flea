//! Transfers Flea's packed BGRA raster buffers into GPUI without copying.
use gpui::{ImageFrame, RenderImage};
use image::RgbaImage;
use std::time::Duration;

fn packed(buffer: RgbaImage) -> (u32, u32, Vec<u8>) {
    let (width, height) = buffer.dimensions();
    let mut pixels = buffer.into_raw();
    pixels.truncate(width as usize * height as usize * 4);
    (width, height, pixels)
}

pub(crate) fn still(buffer: RgbaImage) -> RenderImage {
    let (width, height, pixels) = packed(buffer);
    RenderImage::from_bgra(width, height, pixels).expect("valid packed BGRA raster")
}

pub(crate) fn timed(buffer: RgbaImage, delay: Duration) -> Option<ImageFrame> {
    let (width, height, pixels) = packed(buffer);
    ImageFrame::from_bgra(width, height, pixels, delay).ok()
}
