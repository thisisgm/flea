use super::{byte, opaque_byte, straight, vertical_strip, Axis};
use std::arch::aarch64::*;

pub(super) fn vertical<const ALPHA: bool>(source: &[u8], weights: &[f32], sums: &mut [f32]) {
    let stride = sums.len();
    let (blocks, tail) = sums.as_chunks_mut::<32>();
    for (block, total) in blocks.iter_mut().enumerate() {
        let offset = block * 32;
        // SAFETY: NEON is baseline. Each block has 32 readable source bytes and writable floats.
        unsafe {
            let mut accumulators = [vdupq_n_f32(0.); 8];
            for (row, &weight) in source.chunks_exact(stride).zip(weights) {
                for (pair, sum) in accumulators.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let bytes = vld1_u8(row.as_ptr().add(offset + pair * 8));
                    let words = vmovl_u8(bytes);
                    let samples = [vmovl_u16(vget_low_u16(words)), vmovl_high_u16(words)];
                    for (sum, sample) in sum.iter_mut().zip(samples) {
                        let mut values = vcvtq_f32_u32(sample);
                        if ALPHA {
                            let alpha = vdupq_laneq_f32::<3>(values);
                            let premultiplied =
                                vdivq_f32(vmulq_f32(values, alpha), vdupq_n_f32(255.));
                            values = vsetq_lane_f32::<3>(vgetq_lane_f32::<3>(alpha), premultiplied);
                        }
                        *sum = vaddq_f32(*sum, vmulq_n_f32(values, weight));
                    }
                }
            }
            for (out, sum) in total.as_chunks_mut::<4>().0.iter_mut().zip(accumulators) {
                vst1q_f32(out.as_mut_ptr(), sum);
            }
        }
    }
    if !tail.is_empty() {
        vertical_strip::<ALPHA>(source, stride, weights, blocks.len() * 32, tail);
    }
}

pub(super) fn horizontal<const N: usize, const ALPHA: bool>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    for (pixel, tap) in line.as_chunks_mut::<4>().0.iter_mut().zip(&columns.taps) {
        let weights = columns.weights(tap);
        let start = tap.first * N;
        let span = &sums[start..start + weights.len() * N + usize::from(N == 3)];
        // SAFETY: NEON is baseline. The checked span includes four floats at each tap.
        unsafe {
            let mut total = vdupq_n_f32(0.);
            for (i, &weight) in weights.iter().enumerate() {
                let values = vld1q_f32(span.as_ptr().add(i * N));
                total = vaddq_f32(total, vmulq_n_f32(values, weight));
            }
            if ALPHA {
                let mut values = [0.; 4];
                vst1q_f32(values.as_mut_ptr(), total);
                for c in 0..3 {
                    pixel[order[c]] = straight(values[c], values[3]);
                }
                pixel[order[3]] = byte(values[3]);
            } else {
                let clamped = vminq_f32(vmaxq_f32(total, vdupq_n_f32(0.)), vdupq_n_f32(255.));
                let rounded = vcvtaq_u32_f32(clamped);
                pixel[order[0]] = vgetq_lane_u32::<0>(rounded) as u8;
                pixel[order[1]] = vgetq_lane_u32::<1>(rounded) as u8;
                pixel[order[2]] = vgetq_lane_u32::<2>(rounded) as u8;
                pixel[order[3]] = if N == 3 {
                    opaque_byte(alpha, weights)
                } else {
                    vgetq_lane_u32::<3>(rounded) as u8
                };
            }
        }
    }
}
