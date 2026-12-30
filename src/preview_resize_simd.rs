use super::{byte, opaque_byte, Axis};

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

#[cfg(target_arch = "x86_64")]
#[path = "preview_resize_horizontal.rs"]
mod horizontal;
#[cfg(target_arch = "x86_64")]
use horizontal::{horizontal_avx2, horizontal_fma, horizontal_sse2};
#[cfg(target_arch = "aarch64")]
#[path = "preview_resize_neon.rs"]
mod neon;

#[derive(Clone, Copy)]
pub(super) struct Kernel(Kind);

#[derive(Clone, Copy)]
enum Kind {
    #[cfg(any(test, not(target_arch = "aarch64")))]
    Scalar,
    #[cfg(target_arch = "aarch64")]
    Neon,
    #[cfg(target_arch = "x86_64")]
    Sse2,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(target_arch = "x86_64")]
    Avx2Fma,
}

impl Kernel {
    pub(super) fn detect() -> Self {
        #[cfg(target_arch = "aarch64")]
        {
            Self(Kind::Neon)
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            #[cfg(target_arch = "x86_64")]
            {
                if is_x86_feature_detected!("avx2") {
                    return Self(if is_x86_feature_detected!("fma") {
                        Kind::Avx2Fma
                    } else {
                        Kind::Avx2
                    });
                }
                if is_x86_feature_detected!("sse2") {
                    return Self(Kind::Sse2);
                }
            }
            Self(Kind::Scalar)
        }
    }

    pub(super) fn detect_exact() -> Self {
        let kernel = Self::detect();
        #[cfg(target_arch = "x86_64")]
        if matches!(kernel.0, Kind::Avx2Fma) {
            return Self(Kind::Avx2);
        }
        kernel
    }

    #[cfg(test)]
    pub(super) fn available() -> Vec<(&'static str, Self)> {
        let mut kernels = vec![("scalar", Self(Kind::Scalar))];
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("sse2") {
                kernels.push(("sse2", Self(Kind::Sse2)));
            }
            if is_x86_feature_detected!("avx2") {
                kernels.push(("avx2", Self(Kind::Avx2)));
                if is_x86_feature_detected!("fma") {
                    kernels.push(("avx2-fma", Self(Kind::Avx2Fma)));
                }
            }
        }
        #[cfg(target_arch = "aarch64")]
        kernels.push(("neon", Self(Kind::Neon)));
        kernels
    }

    pub(super) fn vertical<const ALPHA: bool>(
        self,
        source: &[u8],
        weights: &[f32],
        sums: &mut [f32],
    ) {
        match self.0 {
            #[cfg(any(test, not(target_arch = "aarch64")))]
            Kind::Scalar => vertical_scalar::<ALPHA>(source, weights, sums),
            #[cfg(target_arch = "aarch64")]
            Kind::Neon => neon::vertical::<ALPHA>(source, weights, sums),
            #[cfg(target_arch = "x86_64")]
            Kind::Sse2 => {
                // SAFETY: SSE2 is detected before selecting this kernel. The band provides all tap rows.
                unsafe { vertical_sse2::<ALPHA>(source, weights, sums) };
            }
            #[cfg(target_arch = "x86_64")]
            Kind::Avx2 => {
                // SAFETY: AVX2 is detected before selecting this kernel. The band provides all tap rows.
                unsafe { vertical_avx2::<ALPHA, false>(source, weights, sums) };
            }
            #[cfg(target_arch = "x86_64")]
            Kind::Avx2Fma => {
                // SAFETY: Both AVX2 and FMA were detected. Straight alpha keeps the unfused path.
                unsafe {
                    if ALPHA {
                        vertical_avx2::<true, false>(source, weights, sums);
                    } else {
                        vertical_fma(source, weights, sums);
                    }
                }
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
        if matches!(N, 3 | 4) && matches!(self.0, Kind::Avx2 | Kind::Avx2Fma) {
            // SAFETY: Both variants detect AVX2, and only Avx2Fma enables fusion.
            unsafe {
                if !ALPHA
                    && matches!(self.0, Kind::Avx2Fma)
                    && line.len() / 4 >= 128
                    && (N == 4 || alpha.is_none())
                    && matches!(order, [0, 1, 2, 3] | [2, 1, 0, 3])
                {
                    horizontal_fma::<N>(sums, columns, line, order, alpha);
                } else {
                    horizontal_avx2::<N, ALPHA, false>(sums, columns, line, order, alpha);
                }
            }
            return;
        }
        #[cfg(target_arch = "x86_64")]
        if matches!(N, 3 | 4) && matches!(self.0, Kind::Sse2) {
            // SAFETY: Both x86 kernels detect SSE2 or AVX2. The row includes a pad for N=3.
            unsafe { horizontal_sse2::<N, ALPHA>(sums, columns, line, order, alpha) };
            return;
        }
        #[cfg(target_arch = "aarch64")]
        if matches!(N, 3 | 4) && matches!(self.0, Kind::Neon) {
            neon::horizontal::<N, ALPHA>(sums, columns, line, order, alpha);
            return;
        }
        horizontal_scalar::<N, ALPHA>(sums, columns, line, order, alpha);
    }
}

#[cfg(any(test, not(target_arch = "aarch64")))]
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
unsafe fn vertical_avx2<const ALPHA: bool, const FMA: bool>(
    source: &[u8],
    weights: &[f32],
    sums: &mut [f32],
) {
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
                *sum = if FMA {
                    // SAFETY: Only vertical_fma enables this specialization.
                    unsafe { _mm256_fmadd_ps(values, weight, *sum) }
                } else {
                    _mm256_add_ps(*sum, _mm256_mul_ps(values, weight))
                };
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
#[target_feature(enable = "avx2,fma")]
unsafe fn vertical_fma(source: &[u8], weights: &[f32], sums: &mut [f32]) {
    // SAFETY: The caller detects both features and the input holds all tap rows.
    unsafe { vertical_avx2::<false, true>(source, weights, sums) }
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
