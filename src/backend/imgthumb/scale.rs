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
    if channels == 3 {
        downscale_rgb(&pixels, sw, sh, tw, th)
    } else {
        downscale_rgba(&pixels, sw, sh, tw, th)
    }
}

#[inline]
fn accumulate_row(acc: &mut [f32], horiz: &[f32], weight: f32) {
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

fn downsample_row_rgb(src_row: &[u8], x_spans: &[Span], dst: &mut [f32]) {
    for (dst_px, span) in dst.as_chunks_mut::<3>().0.iter_mut().zip(x_spans) {
        let start = span.start;
        let end = span.end;
        if start + 1 == end {
            let p = start * 3;
            let px = &src_row[p..p + 3];
            dst_px[0] = f32::from(px[0]);
            dst_px[1] = f32::from(px[1]);
            dst_px[2] = f32::from(px[2]);
            continue;
        }
        let first = &src_row[start * 3..start * 3 + 3];
        let last = &src_row[(end - 1) * 3..end * 3];
        let (mut mr, mut mg, mut mb) = (0u32, 0u32, 0u32);
        for px in src_row[(start + 1) * 3..(end - 1) * 3].as_chunks::<3>().0 {
            mr += u32::from(px[0]);
            mg += u32::from(px[1]);
            mb += u32::from(px[2]);
        }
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

fn downscale_rgb(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Option<Vec<u8>> {
    let x_spans = build_spans(sw, tw);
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
                downsample_row_rgb(row, &x_spans, &mut horiz);
                cached_sy = Some(sy);
            }
            accumulate_row(&mut acc, &horiz, span_weight(span, sy));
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

fn downsample_row_rgba(src_row: &[u8], x_spans: &[Span], dst: &mut [f32]) {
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
        let (mut mr, mut mg, mut mb, mut ma) = (0u64, 0u64, 0u64, 0u64);
        for px in src_row[(start + 1) * 4..(end - 1) * 4].as_chunks::<4>().0 {
            let a = u64::from(px[3]);
            mr += u64::from(px[0]) * a;
            mg += u64::from(px[1]) * a;
            mb += u64::from(px[2]) * a;
            ma += a;
        }
        let inv = span.inv_total;
        dst_px[0] = (f32::from(first[0]) * fa + mr as f32 + f32::from(last[0]) * la) * inv;
        dst_px[1] = (f32::from(first[1]) * fa + mg as f32 + f32::from(last[1]) * la) * inv;
        dst_px[2] = (f32::from(first[2]) * fa + mb as f32 + f32::from(last[2]) * la) * inv;
        dst_px[3] = (fa + ma as f32 + la) * inv;
    }
}

// Premultiplied-alpha area averaging avoids dark fringes where opaque edges meet transparent pixels.
fn downscale_rgba(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Option<Vec<u8>> {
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
                downsample_row_rgba(row, &x_spans, &mut horiz);
                cached_sy = Some(sy);
            }
            accumulate_row(&mut acc, &horiz, span_weight(span, sy));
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
mod tests {
    use super::*;

    // For 5 -> 3, each axis has rational weights [3/5, 2/5], [1/5, 3/5, 1/5], [2/5, 3/5].
    // Denominator 25 is odd, so exact RGB and alpha averages never land on a .5 rounding tie.
    #[test]
    fn downscale_rgb_fractional_5x5_to_3x3_matches_exact_area_average() {
        let spans = build_spans(5, 3);
        assert_eq!(
            spans.iter().map(|s| (s.start, s.end)).collect::<Vec<_>>(),
            [(0, 2), (1, 4), (3, 5)]
        );

        let mut src = Vec::with_capacity(5 * 5 * 3);
        for y in 0..5u8 {
            for x in 0..5u8 {
                let r = 10 + x * 47 + y * 13;
                let g = 240 - x * 11 - y * 43;
                let b = 19 + ((x * 3 + y * 5) % 13) * 17 + y * 7;
                src.extend_from_slice(&[r, g, b]);
            }
        }

        let out = downscale(src, 5, 5, 3, 3, 3).expect("5x5 -> 3x3 rgb downscale");
        let expected: [[u8; 3]; 9] = [
            [34, 218, 76],
            [109, 201, 140],
            [184, 183, 151],
            [55, 150, 126],
            [130, 132, 119],
            [205, 114, 139],
            [76, 81, 150],
            [151, 63, 125],
            [226, 46, 127],
        ];
        assert_eq!(out.as_chunks::<3>().0, &expected);
    }

    #[test]
    fn downscale_rgba_fractional_5x5_to_3x3_matches_exact_premultiplied_area_average() {
        let alphas: [[u8; 5]; 5] = [
            [0, 37, 89, 149, 211],
            [23, 71, 131, 193, 241],
            [53, 107, 167, 227, 17],
            [79, 139, 199, 251, 43],
            [113, 173, 233, 61, 181],
        ];

        let mut src = Vec::with_capacity(5 * 5 * 4);
        for (y, row_alphas) in alphas.iter().enumerate() {
            for (x, &a) in row_alphas.iter().enumerate() {
                let (r, g, b) = if (x, y) == (0, 0) {
                    // Transparent pixel with bright RGB must not bleed into neighbor color channels.
                    (250, 12, 240)
                } else {
                    let (xu, yu) = (x as u8, y as u8);
                    (
                        15 + xu * 41 + yu * 19,
                        235 - xu * 17 - yu * 37,
                        25 + ((xu * 7 + yu * 2) % 11) * 19 + xu * 5,
                    )
                };
                src.extend_from_slice(&[r, g, b, a]);
            }
        }

        let out = downscale(src, 5, 5, 3, 3, 4).expect("5x5 -> 3x3 rgba downscale");
        let expected: [[u8; 4]; 9] = [
            [60, 197, 158, 26],
            [115, 179, 130, 107],
            [174, 156, 167, 200],
            [80, 145, 82, 74],
            [142, 122, 138, 166],
            [186, 110, 126, 130],
            [106, 91, 128, 123],
            [164, 69, 103, 191],
            [230, 40, 117, 130],
        ];
        assert_eq!(out.as_chunks::<4>().0, &expected);

        // Fully transparent source pixels with non-zero RGB must zero-fill output without NaN.
        let transparent = [240u8, 180, 90, 0].repeat(5 * 5);
        let cleared = downscale(transparent, 5, 5, 3, 3, 4).expect("transparent rgba downscale");
        assert_eq!(cleared, vec![0u8; 3 * 3 * 4]);
    }
}
