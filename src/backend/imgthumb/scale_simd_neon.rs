use super::{accumulate_scalar, sum_rgb_scalar, sum_rgba_scalar, MAX_RGBA_SPAN};
use std::arch::aarch64::*;

pub(super) fn sum_rgb(src: &[u8]) -> [u32; 3] {
    let (blocks, tail) = src.as_chunks::<24>();
    let mut sum = sum_rgb_scalar(tail);
    for block in blocks {
        // SAFETY: NEON is baseline. Each interleaved block holds 24 readable bytes.
        unsafe {
            let uint8x8x3_t(r, g, b) = vld3_u8(block.as_ptr());
            sum[0] += u32::from(vaddlv_u8(r));
            sum[1] += u32::from(vaddlv_u8(g));
            sum[2] += u32::from(vaddlv_u8(b));
        }
    }
    sum
}

pub(super) fn sum_rgba(src: &[u8]) -> [u64; 4] {
    let (blocks, tail) = src.as_chunks::<32>();
    if blocks.is_empty() || src.len() / 4 > MAX_RGBA_SPAN {
        return sum_rgba_scalar(src);
    }
    let mut sum = sum_rgba_scalar(tail);
    // SAFETY: NEON is baseline. Each interleaved block holds 32 readable bytes.
    unsafe {
        let mut totals = [vdupq_n_u32(0); 4];
        for block in blocks {
            let uint8x8x4_t(r, g, b, a) = vld4_u8(block.as_ptr());
            for (acc, channel) in totals.iter_mut().zip([r, g, b]) {
                *acc = vpadalq_u16(*acc, vmull_u8(channel, a));
            }
            totals[3] = vpadalq_u16(totals[3], vmovl_u8(a));
        }
        for (sum, vector) in sum.iter_mut().zip(totals) {
            *sum += u64::from(vaddvq_u32(vector));
        }
    }
    sum
}

pub(super) fn accumulate(acc: &mut [f32], row: &[f32], weight: f32) {
    let (blocks, tail) = acc.as_chunks_mut::<4>();
    let (rows, row_tail) = row.as_chunks::<4>();
    // SAFETY: NEON is baseline. Each pair provides four input floats and four writable floats.
    unsafe {
        for (dst, src) in blocks.iter_mut().zip(rows) {
            let incoming = vld1q_f32(src.as_ptr());
            let prior = vld1q_f32(dst.as_ptr());
            vst1q_f32(
                dst.as_mut_ptr(),
                vaddq_f32(prior, vmulq_n_f32(incoming, weight)),
            );
        }
    }
    accumulate_scalar(tail, row_tail, weight);
}
