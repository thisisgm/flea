use super::{byte, opaque_byte, Axis};

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

#[derive(Clone, Copy)]
pub(super) struct Kernel(Kind);

#[derive(Clone, Copy)]
enum Kind {
    Scalar,
    #[cfg(target_arch = "x86_64")]
    Sse2,
    #[cfg(target_arch = "x86_64")]
    Avx2,
}

impl Kernel {
    pub(super) fn detect() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("avx2") {
                return Self(Kind::Avx2);
            }
            if is_x86_feature_detected!("sse2") {
                return Self(Kind::Sse2);
            }
        }
        Self(Kind::Scalar)
    }

    #[cfg(test)]
    pub(super) fn available() -> Vec<(&'static str, Self)> {
        let kernels = vec![("scalar", Self(Kind::Scalar))];
        #[cfg(target_arch = "x86_64")]
        let kernels = {
            let mut kernels = kernels;
            if is_x86_feature_detected!("sse2") {
                kernels.push(("sse2", Self(Kind::Sse2)));
            }
            if is_x86_feature_detected!("avx2") {
                kernels.push(("avx2", Self(Kind::Avx2)));
            }
            kernels
        };
        kernels
    }

    pub(super) fn vertical<const ALPHA: bool>(
        self,
        source: &[u8],
        weights: &[f32],
        sums: &mut [f32],
    ) {
        match self.0 {
            Kind::Scalar => vertical_scalar::<ALPHA>(source, weights, sums),
            #[cfg(target_arch = "x86_64")]
            Kind::Sse2 => {
                // SAFETY: SSE2 is detected before selecting this kernel. The band provides all tap rows.
                unsafe { vertical_sse2::<ALPHA>(source, weights, sums) };
            }
            #[cfg(target_arch = "x86_64")]
            Kind::Avx2 => {
                // SAFETY: AVX2 is detected before selecting this kernel. The band provides all tap rows.
                unsafe { vertical_avx2::<ALPHA>(source, weights, sums) };
            }
        }
    }

    pub(super) fn horizontal<const N: usize, const ALPHA: bool>(
        self,
        sums: &[f32],
        columns: &Axis,
        line: &mut [u8],
        order: [usize; 4],
        alpha: Option<f32>,
    ) {
        #[cfg(target_arch = "x86_64")]
        if matches!(N, 3 | 4) && matches!(self.0, Kind::Sse2 | Kind::Avx2) {
            // SAFETY: Both x86 kernels detect SSE2 or AVX2. The row includes a pad for N=3.
            unsafe { horizontal_sse2::<N, ALPHA>(sums, columns, line, order, alpha) };
            return;
        }
        horizontal_scalar::<N, ALPHA>(sums, columns, line, order, alpha);
    }
}

fn vertical_scalar<const ALPHA: bool>(source: &[u8], weights: &[f32], sums: &mut [f32]) {
    const SCALAR_STRIP_WIDTH: usize = 512;
    let stride = sums.len();
    // Keep the accumulator and each source strip small even on very wide images.
    for (tile, sums) in sums.chunks_mut(SCALAR_STRIP_WIDTH).enumerate() {
        vertical_strip::<ALPHA>(source, stride, weights, tile * SCALAR_STRIP_WIDTH, sums);
    }
}

fn vertical_strip<const ALPHA: bool>(
    source: &[u8],
    stride: usize,
    weights: &[f32],
    offset: usize,
    sums: &mut [f32],
) {
    let end = offset + sums.len();
    sums.fill(0.);
    for (row, &weight) in source.chunks_exact(stride).zip(weights) {
        let row = &row[offset..end];
        if ALPHA {
            for (sum, pixel) in sums
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(row.as_chunks::<4>().0)
            {
                let alpha = f32::from(pixel[3]);
                for channel in 0..3 {
                    sum[channel] += f32::from(pixel[channel]) * alpha / 255. * weight;
                }
                sum[3] += alpha * weight;
            }
        } else {
            for (sum, &value) in sums.iter_mut().zip(row) {
                *sum += f32::from(value) * weight;
            }
        }
    }
}

fn horizontal_scalar<const N: usize, const ALPHA: bool>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    for (pixel, tap) in line.as_chunks_mut::<4>().0.iter_mut().zip(&columns.taps) {
        let weights = columns.weights(tap);
        let span = &sums[tap.first * N..(tap.first + weights.len()) * N];
        let mut total = [0.; N];
        for (sample, &weight) in span.as_chunks::<N>().0.iter().zip(weights) {
            for (sum, &value) in total.iter_mut().zip(sample) {
                *sum += value * weight;
            }
        }
        for c in 0..3 {
            let value = total[if N == 1 { 0 } else { c }];
            pixel[order[c]] = if ALPHA {
                straight(value, total[3])
            } else {
                byte(value)
            };
        }
        pixel[order[3]] = if N == 4 {
            byte(total[3])
        } else {
            opaque_byte(alpha, weights)
        };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn vertical_avx2<const ALPHA: bool>(source: &[u8], weights: &[f32], sums: &mut [f32]) {
    let stride = sums.len();
    let (blocks, tail) = sums.as_chunks_mut::<32>();
    for (block, total) in blocks.iter_mut().enumerate() {
        let offset = block * 32;
        let mut accumulators = [_mm256_setzero_ps(); 4];
        for (row, &weight) in source.chunks_exact(stride).zip(weights) {
            let weight = _mm256_set1_ps(weight);
            for (lane, sum) in accumulators.iter_mut().enumerate() {
                // SAFETY: AVX2 is enabled. Each block holds four eight-byte loads inside the row.
                let bytes = unsafe { _mm_loadl_epi64(row.as_ptr().add(offset + lane * 8).cast()) };
                let mut values = _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(bytes));
                if ALPHA {
                    let alpha = _mm256_permute_ps::<255>(values);
                    let premultiplied =
                        _mm256_mul_ps(_mm256_mul_ps(values, alpha), _mm256_set1_ps(1. / 255.));
                    values = _mm256_blend_ps::<0x88>(premultiplied, values);
                }
                *sum = _mm256_add_ps(*sum, _mm256_mul_ps(values, weight));
            }
        }
        for (total, sum) in total.as_chunks_mut::<8>().0.iter_mut().zip(accumulators) {
            // SAFETY: AVX2 is enabled and total has eight writable floats.
            unsafe { _mm256_storeu_ps(total.as_mut_ptr(), sum) };
        }
    }
    if !tail.is_empty() {
        vertical_strip::<ALPHA>(source, stride, weights, blocks.len() * 32, tail);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn vertical_sse2<const ALPHA: bool>(source: &[u8], weights: &[f32], sums: &mut [f32]) {
    let stride = sums.len();
    let (blocks, tail) = sums.as_chunks_mut::<4>();
    let zero = _mm_setzero_si128();
    for (block, total) in blocks.iter_mut().enumerate() {
        let offset = block * 4;
        let mut sum = _mm_setzero_ps();
        for (row, &weight) in source.chunks_exact(stride).zip(weights) {
            // SAFETY: SSE2 is enabled and each full block has four bytes in every row.
            let raw = unsafe { row.as_ptr().add(offset).cast::<i32>().read_unaligned() };
            let bytes = _mm_cvtsi32_si128(raw);
            let ints = _mm_unpacklo_epi16(_mm_unpacklo_epi8(bytes, zero), zero);
            let mut values = _mm_cvtepi32_ps(ints);
            if ALPHA {
                let alpha = _mm_shuffle_ps::<255>(values, values);
                let premultiplied = _mm_mul_ps(_mm_mul_ps(values, alpha), _mm_set1_ps(1. / 255.));
                let alpha_mask = _mm_castsi128_ps(_mm_set_epi32(-1, 0, 0, 0));
                values = _mm_or_ps(
                    _mm_and_ps(alpha_mask, values),
                    _mm_andnot_ps(alpha_mask, premultiplied),
                );
            }
            sum = _mm_add_ps(sum, _mm_mul_ps(values, _mm_set1_ps(weight)));
        }
        // SAFETY: SSE2 is enabled here and total has four writable floats.
        unsafe { _mm_storeu_ps(total.as_mut_ptr(), sum) };
    }
    if !tail.is_empty() {
        vertical_strip::<ALPHA>(source, stride, weights, blocks.len() * 4, tail);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn horizontal_sse2<const N: usize, const ALPHA: bool>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    let zero = _mm_setzero_ps();
    let max = _mm_set1_ps(255.);
    let half = _mm_set1_ps(0.5);
    let one = _mm_set1_epi32(1);
    for (pixel, tap) in line.as_chunks_mut::<4>().0.iter_mut().zip(&columns.taps) {
        let weights = columns.weights(tap);
        let start = tap.first * N;
        let span = &sums[start..start + (weights.len() - 1) * N + 4];
        let mut sum = zero;
        for (i, &weight) in weights.iter().enumerate() {
            // SAFETY: SSE2 is enabled and the checked span includes four floats at every tap.
            let value = unsafe { _mm_loadu_ps(span.as_ptr().add(i * N)) };
            sum = _mm_add_ps(sum, _mm_mul_ps(value, _mm_set1_ps(weight)));
        }
        if ALPHA {
            let mut values = [0.; 4];
            // SAFETY: SSE2 is enabled and values has four writable floats.
            unsafe { _mm_storeu_ps(values.as_mut_ptr(), sum) };
            for c in 0..3 {
                pixel[order[c]] = straight(values[c], values[3]);
            }
            pixel[order[3]] = byte(values[3]);
            continue;
        }
        let sum = _mm_min_ps(_mm_max_ps(sum, zero), max);
        let truncated = _mm_cvttps_epi32(sum);
        // Compare the fraction to 0.5 so values just below a tie stay below it.
        let fraction = _mm_sub_ps(sum, _mm_cvtepi32_ps(truncated));
        let round_up = _mm_and_si128(_mm_castps_si128(_mm_cmpge_ps(fraction, half)), one);
        let rounded = _mm_add_epi32(truncated, round_up);
        let packed = _mm_packs_epi32(rounded, rounded);
        let mut bytes = _mm_cvtsi128_si32(_mm_packus_epi16(packed, packed)).to_le_bytes();
        if N == 3 {
            bytes[3] = opaque_byte(alpha, weights);
        }
        for c in 0..4 {
            pixel[order[c]] = bytes[c];
        }
    }
}

fn straight(value: f32, alpha: f32) -> u8 {
    if alpha > 0. {
        byte(value * 255. / alpha)
    } else {
        0
    }
}

#[cfg(test)]
#[test]
fn resize_dispatch_uses_the_fastest_available_kernel() {
    let (name, kernel) = Kernel::available().pop().unwrap();
    assert_eq!(
        std::mem::discriminant(&Kernel::detect().0),
        std::mem::discriminant(&kernel.0)
    );
    println!("Quick Look resize runtime kernel: {name}");
}
