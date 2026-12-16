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

fn downscale_rgb(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Option<Vec<u8>> {
    let x_spans = build_spans(sw, tw);
    let y_spans = build_spans(sh, th);
    let (sw_u, sh_u, tw_u, th_u) = (sw as usize, sh as usize, tw as usize, th as usize);
    let mut mid = vec![0.0f32; tw_u.checked_mul(sh_u)?.checked_mul(3)?];
    for y in 0..sh_u {
        let src_row = y * sw_u * 3;
        let mid_row = y * tw_u * 3;
        for (dx, span) in x_spans.iter().enumerate() {
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for sx in span.start..span.end {
                let w = span_weight(span, sx);
                let p = src_row + sx * 3;
                r += f32::from(src[p]) * w;
                g += f32::from(src[p + 1]) * w;
                b += f32::from(src[p + 2]) * w;
            }
            let d = mid_row + dx * 3;
            mid[d] = r * span.inv_total;
            mid[d + 1] = g * span.inv_total;
            mid[d + 2] = b * span.inv_total;
        }
    }
    let mut out = vec![0u8; tw_u.checked_mul(th_u)?.checked_mul(3)?];
    for (dy, span) in y_spans.iter().enumerate() {
        let out_row = dy * tw_u * 3;
        for dx in 0..tw_u {
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for sy in span.start..span.end {
                let w = span_weight(span, sy);
                let p = (sy * tw_u + dx) * 3;
                r += mid[p] * w;
                g += mid[p + 1] * w;
                b += mid[p + 2] * w;
            }
            let d = out_row + dx * 3;
            out[d] = to_u8(r * span.inv_total);
            out[d + 1] = to_u8(g * span.inv_total);
            out[d + 2] = to_u8(b * span.inv_total);
        }
    }
    Some(out)
}

// Premultiplied-alpha area averaging avoids dark fringes where opaque edges meet transparent pixels.
fn downscale_rgba(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Option<Vec<u8>> {
    let x_spans = build_spans(sw, tw);
    let y_spans = build_spans(sh, th);
    let (sw_u, sh_u, tw_u, th_u) = (sw as usize, sh as usize, tw as usize, th as usize);
    let mut mid = vec![0.0f32; tw_u.checked_mul(sh_u)?.checked_mul(4)?];
    for y in 0..sh_u {
        let src_row = y * sw_u * 4;
        let mid_row = y * tw_u * 4;
        for (dx, span) in x_spans.iter().enumerate() {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sx in span.start..span.end {
                let w = span_weight(span, sx);
                let p = src_row + sx * 4;
                let alpha = f32::from(src[p + 3]) * w;
                r += f32::from(src[p]) * alpha;
                g += f32::from(src[p + 1]) * alpha;
                b += f32::from(src[p + 2]) * alpha;
                a += alpha;
            }
            let d = mid_row + dx * 4;
            mid[d] = r * span.inv_total;
            mid[d + 1] = g * span.inv_total;
            mid[d + 2] = b * span.inv_total;
            mid[d + 3] = a * span.inv_total;
        }
    }
    let mut out = vec![0u8; tw_u.checked_mul(th_u)?.checked_mul(4)?];
    for (dy, span) in y_spans.iter().enumerate() {
        let out_row = dy * tw_u * 4;
        for dx in 0..tw_u {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in span.start..span.end {
                let w = span_weight(span, sy);
                let p = (sy * tw_u + dx) * 4;
                r += mid[p] * w;
                g += mid[p + 1] * w;
                b += mid[p + 2] * w;
                a += mid[p + 3] * w;
            }
            let d = out_row + dx * 4;
            let avg_a = a * span.inv_total;
            if a > 0.0 {
                let inv_a = 1.0 / a;
                out[d] = to_u8(r * inv_a);
                out[d + 1] = to_u8(g * inv_a);
                out[d + 2] = to_u8(b * inv_a);
                out[d + 3] = to_u8(avg_a);
            } else {
                out[d] = 0;
                out[d + 1] = 0;
                out[d + 2] = 0;
                out[d + 3] = 0;
            }
        }
    }
    Some(out)
}
