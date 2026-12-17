//! Off-thread thumbnail decode and slot-sized Catmull-Rom downscaling into GPUI BGRA textures.
use crate::g2::quick_look_overlay::resize::reduce;
use gpui::{Asset, AsyncApp, Context, ImageAssetLoader, RenderImage, Resource, Task};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    sync::Arc,
};

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_DECODE_BYTES: usize = 64 * 1024 * 1024;

pub(crate) struct Decoded {
    pub(crate) image: Arc<RenderImage>,
    // Some(edge) when the source exceeded edge and was downscaled; None when full source resolution.
    pub(crate) capped: Option<u32>,
}

enum PngOutcome {
    Decoded(Decoded),
    Invalid,
    NotPng,
}

/// Aspect-preserving dimensions fitting inside `max_edge`, never enlarging a smaller source.
pub(crate) fn fit_edge((sw, sh): (u32, u32), max_edge: u32) -> (u32, u32) {
    let edge = max_edge.max(1);
    if sw <= edge && sh <= edge {
        return (sw, sh);
    }
    let fit = (f64::from(edge) / f64::from(sw.max(1))).min(f64::from(edge) / f64::from(sh.max(1)));
    (
        ((f64::from(sw) * fit).round() as u32).clamp(1, sw.max(1)),
        ((f64::from(sh) * fit).round() as u32).clamp(1, sh.max(1)),
    )
}

pub(super) fn needs_upgrade(capped: Option<u32>, target: Option<u32>) -> bool {
    match (capped, target) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(have), Some(want)) => want > have,
    }
}

pub(super) fn oversized((w, h): (u32, u32), target: Option<u32>) -> bool {
    target.is_some_and(|edge| {
        let edge = edge.max(1);
        w > edge || h > edge
    })
}

pub(super) async fn load_file(
    file: &str,
    target: Option<u32>,
    cx: &mut AsyncApp,
    lease: Arc<crate::heap_trim::DecodeLease>,
) -> Option<Decoded> {
    load_file_with(file, target, cx, lease, || {}).await
}

async fn load_file_with(
    file: &str,
    target: Option<u32>,
    cx: &mut AsyncApp,
    lease: Arc<crate::heap_trim::DecodeLease>,
    on_fallback: impl FnOnce(),
) -> Option<Decoded> {
    let path: Arc<Path> = Arc::from(&*flea::bytename::view(file));
    let png_path = Arc::clone(&path);
    let png_lease = lease.clone();
    let png = cx
        .background_executor()
        .spawn(async move {
            let _lease = png_lease;
            decode_png_file(&png_path, target)
        })
        .await;
    match png {
        PngOutcome::Decoded(decoded) => Some(decoded),
        PngOutcome::Invalid => None,
        PngOutcome::NotPng => {
            cx.update(|app| {
                on_fallback();
                let fallback = <ImageAssetLoader as Asset>::load(Resource::Path(path), app);
                app.background_executor().spawn(async move {
                    let _lease = lease;
                    Some(fit_loaded(fallback.await.ok()?, target))
                })
            })
            .await
        }
    }
}

#[cfg(test)]
#[path = "decode_tests.rs"]
mod tests;

pub(super) fn spawn_shrink<T: 'static>(
    source: Arc<RenderImage>,
    edge: u32,
    cx: &mut Context<T>,
) -> Task<Option<Decoded>> {
    let lease = crate::heap_trim::begin_decode(cx);
    cx.background_executor().spawn(async move {
        let _lease = lease;
        shrink_image(&source, edge)
    })
}

fn premultiply(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a < 255 {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
}

fn unpremultiply(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a < 255 {
            for c in &mut px[..3] {
                *c = (u16::from(*c) * 255 + a / 2)
                    .checked_div(a)
                    .map_or(0, |v| v.min(255) as u8);
            }
        }
    }
}

fn make_render_image(w: u32, h: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let buffer = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

fn reduce_rgba(
    mut rgba: Vec<u8>,
    size: (u32, u32),
    target: (u32, u32),
    order: [usize; 4],
) -> Vec<u8> {
    let transparent = rgba.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    if transparent {
        premultiply(&mut rgba);
    }
    let mut out = reduce::<4>(&rgba, size, target, order);
    if transparent {
        unpremultiply(&mut out);
    }
    out
}

/// Downscales an already-decoded BGRA RenderImage to fit `max_edge`, preserving aspect and alpha.
pub(crate) fn shrink_image(source: &RenderImage, max_edge: u32) -> Option<Decoded> {
    let size = source.size(0);
    let (sw, sh) = (
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
    );
    if sw == 0 || sh == 0 {
        return None;
    }
    let edge = max_edge.max(1);
    let (tw, th) = fit_edge((sw, sh), edge);
    if tw >= sw && th >= sh {
        return None;
    }
    let bytes = source.as_bytes(0)?;
    let expected = (sw as usize)
        .checked_mul(sh as usize)
        .and_then(|pixels| pixels.checked_mul(4))?;
    if bytes.len() < expected {
        return None;
    }
    let transparent = bytes.as_chunks::<4>().0.iter().any(|px| px[3] < 255);
    let bgra = if transparent {
        reduce_rgba(bytes.to_vec(), (sw, sh), (tw, th), [0, 1, 2, 3])
    } else {
        reduce::<4>(bytes, (sw, sh), (tw, th), [0, 1, 2, 3])
    };
    Some(Decoded {
        image: make_render_image(tw, th, bgra)?,
        capped: Some(edge),
    })
}

fn fit_loaded(image: Arc<RenderImage>, target: Option<u32>) -> Decoded {
    if let Some(edge) = target {
        if let Some(shrunk) = shrink_image(&image, edge) {
            return shrunk;
        }
    }
    Decoded {
        image,
        capped: None,
    }
}

/// Decodes a PNG file off the UI thread, downscaling to `max_edge` before creating a RenderImage.
#[cfg(test)]
pub(crate) fn decode_png(path: &Path, max_edge: Option<u32>) -> Option<Decoded> {
    match decode_png_file(path, max_edge) {
        PngOutcome::Decoded(decoded) => Some(decoded),
        PngOutcome::Invalid | PngOutcome::NotPng => None,
    }
}

fn decode_raw_handoff(path: &Path, max_edge: Option<u32>) -> Option<Decoded> {
    let (sw, sh, bgra) = flea::rawthumb::take_raw(path)?;
    if let Some(edge) = max_edge.map(|edge| edge.max(1)) {
        let (tw, th) = fit_edge((sw, sh), edge);
        if (tw, th) != (sw, sh) {
            let scaled = reduce_rgba(bgra, (sw, sh), (tw, th), [0, 1, 2, 3]);
            return Some(Decoded {
                image: make_render_image(tw, th, scaled)?,
                capped: Some(edge),
            });
        }
    }
    Some(Decoded {
        image: make_render_image(sw, sh, bgra)?,
        capped: None,
    })
}

fn decode_png_file(path: &Path, max_edge: Option<u32>) -> PngOutcome {
    if let Some(decoded) = decode_raw_handoff(path, max_edge) {
        return PngOutcome::Decoded(decoded);
    }
    let Ok(file) = File::open(path) else {
        return PngOutcome::Invalid;
    };
    let mut reader = BufReader::new(file);
    let Ok(head) = reader.fill_buf() else {
        return PngOutcome::Invalid;
    };
    if head.len() < PNG_MAGIC.len() || &head[..PNG_MAGIC.len()] != PNG_MAGIC {
        return PngOutcome::NotPng;
    }
    let mut decoder = png::Decoder::new_with_limits(
        reader,
        png::Limits {
            bytes: MAX_DECODE_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let Ok(mut info_reader) = decoder.read_info() else {
        return PngOutcome::Invalid;
    };
    let (sw, sh) = (info_reader.info().width, info_reader.info().height);
    if sw == 0
        || sh == 0
        || u64::from(sw) * u64::from(sh) > flea::ui_logic_preview_core::pixels::MAX_SOURCE_PIXELS
    {
        return PngOutcome::Invalid;
    }
    let Some(buf_size) = info_reader.output_buffer_size() else {
        return PngOutcome::Invalid;
    };
    let mut raw = vec![0u8; buf_size];
    let Ok(frame) = info_reader.next_frame(&mut raw) else {
        return PngOutcome::Invalid;
    };
    raw.truncate(frame.buffer_size());
    let (colour, depth) = info_reader.output_color_type();
    if depth != png::BitDepth::Eight {
        return PngOutcome::Invalid;
    }
    let expected = (sw as usize)
        .checked_mul(sh as usize)
        .and_then(|pixels| pixels.checked_mul(colour.samples()));
    if expected != Some(raw.len()) {
        return PngOutcome::Invalid;
    }
    let fitted = max_edge.map(|edge| (edge.max(1), fit_edge((sw, sh), edge)));
    let downscale = fitted.filter(|(_, (tw, th))| *tw < sw || *th < sh);
    let ((out_w, out_h), capped, bgra) = match (colour, downscale) {
        (png::ColorType::Rgb, Some((edge, (tw, th)))) => (
            (tw, th),
            Some(edge),
            reduce::<3>(&raw, (sw, sh), (tw, th), [2, 1, 0, 3]),
        ),
        (png::ColorType::Rgb, None) => {
            let mut out = Vec::with_capacity(sw as usize * sh as usize * 4);
            for px in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            ((sw, sh), None, out)
        }
        (png::ColorType::Rgba, Some((edge, (tw, th)))) => (
            (tw, th),
            Some(edge),
            reduce_rgba(raw, (sw, sh), (tw, th), [2, 1, 0, 3]),
        ),
        (png::ColorType::Rgba, None) => {
            for px in raw.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            ((sw, sh), None, raw)
        }
        (png::ColorType::Grayscale, Some((edge, (tw, th)))) => (
            (tw, th),
            Some(edge),
            reduce::<1>(&raw, (sw, sh), (tw, th), [2, 1, 0, 3]),
        ),
        (png::ColorType::Grayscale, None) => {
            let mut out = Vec::with_capacity(sw as usize * sh as usize * 4);
            for &l in &raw {
                out.extend_from_slice(&[l, l, l, 255]);
            }
            ((sw, sh), None, out)
        }
        (png::ColorType::GrayscaleAlpha, Some((edge, (tw, th)))) => {
            let mut rgba = Vec::with_capacity(sw as usize * sh as usize * 4);
            for px in raw.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            (
                (tw, th),
                Some(edge),
                reduce_rgba(rgba, (sw, sh), (tw, th), [2, 1, 0, 3]),
            )
        }
        (png::ColorType::GrayscaleAlpha, None) => {
            let mut out = Vec::with_capacity(sw as usize * sh as usize * 4);
            for px in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            ((sw, sh), None, out)
        }
        (png::ColorType::Indexed, _) => return PngOutcome::Invalid,
    };
    match make_render_image(out_w, out_h, bgra) {
        Some(image) => PngOutcome::Decoded(Decoded { image, capped }),
        None => PngOutcome::Invalid,
    }
}
