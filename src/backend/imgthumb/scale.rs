// Aspect-preserving box fit and separable exact area-averaging downscale for image thumbnails.

/// Aspect-preserving dimensions fitting inside `max_size x max_size`, never upscaling smaller images.
pub(crate) fn fit_box(w: u32, h: u32, max_size: u32) -> (u32, u32) {
    if w == 0 || h == 0 || max_size == 0 {
        return (0, 0);
    }
    if w <= max_size && h <= max_size {
        return (w, h);
    }
    if w >= h {
        let th = ((u64::from(h) * u64::from(max_size) + u64::from(w) / 2) / u64::from(w))
            .clamp(1, u64::from(max_size)) as u32;
        (max_size, th)
    } else {
        let tw = ((u64::from(w) * u64::from(max_size) + u64::from(h) / 2) / u64::from(h))
            .clamp(1, u64::from(max_size)) as u32;
        (tw, max_size)
    }
}

#[path = "scale_simd.rs"]
mod simd;

use simd::Kernel;

struct Span {
    start: usize,
    end: usize,
    first_w: f32,
    last_w: f32,
    inv_total: f32,
}

// Each destination pixel integrates the exact fractional overlap of source pixels [src_start, src_end).
fn build_spans(src: u32, dst: u32) -> Vec<Span> {
    let scale = src as f64 / dst as f64;
    let mut spans = Vec::with_capacity(dst as usize);
    for d in 0..dst {
        let left = d as f64 * scale;
        let right = ((d + 1) as f64 * scale).min(src as f64);
        let start = (left.floor() as usize).min(src as usize - 1);
        let end = ((right.ceil() as usize).max(start + 1)).min(src as usize);
        let span = if start + 1 == end {
            Span {
                start,
                end,
                first_w: 1.0,
                last_w: 1.0,
                inv_total: 1.0,
            }
        } else {
            let first_w = ((start + 1) as f64 - left).clamp(0.0, 1.0) as f32;
            let last_w = (right - (end - 1) as f64).clamp(0.0, 1.0) as f32;
            let middle = (end - start - 2) as f32;
            let total = first_w + middle + last_w;
            Span {
                start,
                end,
                first_w,
                last_w,
                inv_total: if total > 0.0 { 1.0 / total } else { 1.0 },
            }
        };
        spans.push(span);
    }
    spans
}

#[inline]
fn span_weight(span: &Span, index: usize) -> f32 {
    if index == span.start {
        span.first_w
    } else if index + 1 == span.end {
        span.last_w
    } else {
        1.0
    }
}

#[inline]
fn to_u8(v: f32) -> u8 {
    v.clamp(0.0, 255.0).round() as u8
}

/// Downscales `pixels` (`sw x sh`, 3-channel RGB or 4-channel RGBA) to `tw x th` via separable area averaging.
pub(crate) fn downscale(
    pixels: Vec<u8>,
    sw: u32,
    sh: u32,
    tw: u32,
    th: u32,
    channels: usize,
) -> Option<Vec<u8>> {
    if tw == 0 || th == 0 || sw == 0 || sh == 0 || (channels != 3 && channels != 4) {
        return None;
    }
    let expected = (sw as usize)
        .checked_mul(sh as usize)?
        .checked_mul(channels)?;
    if pixels.len() < expected {
        return None;
    }
    if sw == tw && sh == th {
        return Some(pixels);
    }
    if tw > sw || th > sh {
        return None;
    }
    let kernel = Kernel::detect();
    if channels == 3 {
        downscale_rgb(&pixels, sw, sh, tw, th, kernel)
    } else {
        downscale_rgba(&pixels, sw, sh, tw, th, kernel)
    }
}

#[inline]
fn accumulate_scalar(acc: &mut [f32], horiz: &[f32], weight: f32) {
    if weight == 1.0 {
        for (a, &h) in acc.iter_mut().zip(horiz) {
            *a += h;
        }
    } else {
        for (a, &h) in acc.iter_mut().zip(horiz) {
            *a += h * weight;
        }
    }
}

#[inline(always)]
fn downsample_row_rgb(
    src_row: &[u8],
    x_spans: &[Span],
    dst: &mut [f32],
    sum: impl Fn(&[u8]) -> [u32; 3],
) {
    let pixels = src_row.as_chunks::<3>().0;
    for (dst_px, span) in dst.as_chunks_mut::<3>().0.iter_mut().zip(x_spans) {
        let pixels = &pixels[span.start..span.end];
        let (first, rest) = pixels.split_first().expect("area span has a first pixel");
        if rest.is_empty() {
            let px = first;
            dst_px[0] = f32::from(px[0]);
            dst_px[1] = f32::from(px[1]);
            dst_px[2] = f32::from(px[2]);
            continue;
        }
        let (last, middle) = rest
            .split_last()
            .expect("multi-pixel span has a last pixel");
        let [mr, mg, mb] = sum(middle.as_flattened());
        let inv = span.inv_total;
        dst_px[0] =
            (f32::from(first[0]) * span.first_w + mr as f32 + f32::from(last[0]) * span.last_w)
                * inv;
        dst_px[1] =
            (f32::from(first[1]) * span.first_w + mg as f32 + f32::from(last[1]) * span.last_w)
                * inv;
        dst_px[2] =
            (f32::from(first[2]) * span.first_w + mb as f32 + f32::from(last[2]) * span.last_w)
                * inv;
    }
}

fn downscale_rgb(
    src: &[u8],
    sw: u32,
    sh: u32,
    tw: u32,
    th: u32,
    kernel: Kernel,
) -> Option<Vec<u8>> {
    let x_spans = build_spans(sw, tw);
    let sample_rgb = kernel.rgb_sampler(&x_spans);
    let y_spans = build_spans(sh, th);
    let (sw_u, tw_u, th_u) = (sw as usize, tw as usize, th as usize);
    let src_stride = sw_u.checked_mul(3)?;
    let row_len = tw_u.checked_mul(3)?;
    let mut horiz = vec![0.0f32; row_len];
    let mut acc = vec![0.0f32; row_len];
    let mut cached_sy: Option<usize> = None;
    let mut out = vec![0u8; row_len.checked_mul(th_u)?];
    for (out_row, span) in out.chunks_exact_mut(row_len).zip(&y_spans) {
        acc.fill(0.0);
        for sy in span.start..span.end {
            if cached_sy != Some(sy) {
                let row = &src[sy * src_stride..(sy + 1) * src_stride];
                sample_rgb(row, &x_spans, &mut horiz);
                cached_sy = Some(sy);
            }
            kernel.accumulate(&mut acc, &horiz, span_weight(span, sy));
        }
        let inv = span.inv_total;
        for (dst_px, acc_px) in out_row
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(acc.as_chunks::<3>().0)
        {
            dst_px[0] = to_u8(acc_px[0] * inv);
            dst_px[1] = to_u8(acc_px[1] * inv);
            dst_px[2] = to_u8(acc_px[2] * inv);
        }
    }
    Some(out)
}

#[inline(always)]
fn downsample_row_rgba(
    src_row: &[u8],
    x_spans: &[Span],
    dst: &mut [f32],
    sum: impl Fn(&[u8]) -> [u64; 4],
) {
    for (dst_px, span) in dst.as_chunks_mut::<4>().0.iter_mut().zip(x_spans) {
        let start = span.start;
        let end = span.end;
        if start + 1 == end {
            let p = start * 4;
            let px = &src_row[p..p + 4];
            let a = f32::from(px[3]);
            dst_px[0] = f32::from(px[0]) * a;
            dst_px[1] = f32::from(px[1]) * a;
            dst_px[2] = f32::from(px[2]) * a;
            dst_px[3] = a;
            continue;
        }
        let first = &src_row[start * 4..start * 4 + 4];
        let last = &src_row[(end - 1) * 4..end * 4];
        let fa = f32::from(first[3]) * span.first_w;
        let la = f32::from(last[3]) * span.last_w;
        let [mr, mg, mb, ma] = sum(&src_row[(start + 1) * 4..(end - 1) * 4]);
        let inv = span.inv_total;
        dst_px[0] = (f32::from(first[0]) * fa + mr as f32 + f32::from(last[0]) * la) * inv;
        dst_px[1] = (f32::from(first[1]) * fa + mg as f32 + f32::from(last[1]) * la) * inv;
        dst_px[2] = (f32::from(first[2]) * fa + mb as f32 + f32::from(last[2]) * la) * inv;
        dst_px[3] = (fa + ma as f32 + la) * inv;
    }
}

// Premultiplied-alpha area averaging avoids dark fringes where opaque edges meet transparent pixels.
fn downscale_rgba(
    src: &[u8],
    sw: u32,
    sh: u32,
    tw: u32,
    th: u32,
    kernel: Kernel,
) -> Option<Vec<u8>> {
    let x_spans = build_spans(sw, tw);
    let y_spans = build_spans(sh, th);
    let (sw_u, tw_u, th_u) = (sw as usize, tw as usize, th as usize);
    let src_stride = sw_u.checked_mul(4)?;
    let row_len = tw_u.checked_mul(4)?;
    let mut horiz = vec![0.0f32; row_len];
    let mut acc = vec![0.0f32; row_len];
    let mut cached_sy: Option<usize> = None;
    let mut out = vec![0u8; row_len.checked_mul(th_u)?];
    for (out_row, span) in out.chunks_exact_mut(row_len).zip(&y_spans) {
        acc.fill(0.0);
        for sy in span.start..span.end {
            if cached_sy != Some(sy) {
                let row = &src[sy * src_stride..(sy + 1) * src_stride];
                kernel.rgba(row, &x_spans, &mut horiz);
                cached_sy = Some(sy);
            }
            kernel.accumulate(&mut acc, &horiz, span_weight(span, sy));
        }
        let inv = span.inv_total;
        for (dst_px, acc_px) in out_row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(acc.as_chunks::<4>().0)
        {
            let a = acc_px[3];
            let avg_a = a * inv;
            if a > 0.0 {
                let inv_a = 1.0 / a;
                dst_px[0] = to_u8(acc_px[0] * inv_a);
                dst_px[1] = to_u8(acc_px[1] * inv_a);
                dst_px[2] = to_u8(acc_px[2] * inv_a);
                dst_px[3] = to_u8(avg_a);
            } else {
                dst_px[0] = 0;
                dst_px[1] = 0;
                dst_px[2] = 0;
                dst_px[3] = 0;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
