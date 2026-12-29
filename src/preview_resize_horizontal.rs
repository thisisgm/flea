use super::{byte, opaque_byte, straight, Axis};
use std::arch::x86_64::*;

#[target_feature(enable = "avx2")]
pub(super) unsafe fn horizontal_avx2<const N: usize, const ALPHA: bool, const FMA: bool>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    let (pairs, tail) = line.as_chunks_mut::<8>();
    for (pixels, pair) in pairs.iter_mut().zip(columns.taps.as_chunks::<2>().0) {
        let left = columns.weights(&pair[0]);
        let right = columns.weights(&pair[1]);
        let a = tap_span::<N>(sums, &pair[0], left);
        let b = tap_span::<N>(sums, &pair[1], right);
        let count = left.len().min(right.len());
        let mut total = _mm256_setzero_ps();
        for i in 0..count {
            // SAFETY: Both checked spans hold four floats at i and AVX2 is enabled.
            let (l, r) = unsafe {
                (
                    _mm_loadu_ps(a.as_ptr().add(i * N)),
                    _mm_loadu_ps(b.as_ptr().add(i * N)),
                )
            };
            let values = _mm256_set_m128(r, l);
            let weights = _mm256_set_m128(_mm_set1_ps(right[i]), _mm_set1_ps(left[i]));
            total = if FMA {
                // SAFETY: Only horizontal_fma enables this specialization.
                unsafe { _mm256_fmadd_ps(values, weights, total) }
            } else {
                _mm256_add_ps(total, _mm256_mul_ps(values, weights))
            };
        }
        let lo = _mm256_castps256_ps128(total);
        let hi = _mm256_extractf128_ps::<1>(total);
        // SAFETY: AVX2 includes SSE2 and each remaining tap fits the checked span.
        unsafe {
            let lo = add_taps::<N>(lo, &a[count * N..], &left[count..]);
            let hi = add_taps::<N>(hi, &b[count * N..], &right[count..]);
            if FMA {
                store_pair::<N>(lo, hi, pixels, order[0] == 2);
            } else {
                store_pixel::<N, ALPHA>(lo, &mut pixels[..4], order, alpha, left);
                store_pixel::<N, ALPHA>(hi, &mut pixels[4..], order, alpha, right);
            }
        }
    }
    if !tail.is_empty() {
        let tap = &columns.taps[pairs.len() * 2];
        let weights = columns.weights(tap);
        // SAFETY: AVX2 includes SSE2 and the checked span holds every tap, including its pad.
        unsafe {
            let total = add_taps::<N>(_mm_setzero_ps(), tap_span::<N>(sums, tap, weights), weights);
            store_pixel::<N, ALPHA>(total, tail, order, alpha, weights);
        }
    }
}

#[target_feature(enable = "avx2,fma")]
pub(super) unsafe fn horizontal_fma<const N: usize>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    // SAFETY: The caller detects both features and supplies the pad required for N=3.
    // The packed output accepts RGB or BGR order and expects opaque implicit alpha for N=3.
    unsafe { horizontal_avx2::<N, false, true>(sums, columns, line, order, alpha) };
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn store_pair<const N: usize>(
    lo: __m128,
    hi: __m128,
    pixels: &mut [u8; 8],
    swap_red_blue: bool,
) {
    let sum = _mm256_min_ps(
        _mm256_max_ps(_mm256_set_m128(hi, lo), _mm256_setzero_ps()),
        _mm256_set1_ps(255.),
    );
    let truncated = _mm256_cvttps_epi32(sum);
    let fraction = _mm256_sub_ps(sum, _mm256_cvtepi32_ps(truncated));
    let up = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GE_OQ>(fraction, _mm256_set1_ps(0.5)));
    let mut rounded = _mm256_add_epi32(truncated, _mm256_and_si256(up, _mm256_set1_epi32(1)));
    if N == 3 {
        rounded = _mm256_blend_epi32::<0x88>(rounded, _mm256_set1_epi32(255));
    }
    if swap_red_blue {
        rounded = _mm256_shuffle_epi32::<0xc6>(rounded);
    }
    let words = _mm256_packs_epi32(rounded, rounded);
    let bytes = _mm256_packus_epi16(words, words);
    let (left, right) = pixels.split_at_mut(4);
    left.copy_from_slice(&_mm256_extract_epi32::<0>(bytes).to_le_bytes());
    right.copy_from_slice(&_mm256_extract_epi32::<4>(bytes).to_le_bytes());
}

fn tap_span<'a, const N: usize>(
    sums: &'a [f32],
    tap: &super::super::Tap,
    weights: &[f32],
) -> &'a [f32] {
    let start = tap.first * N;
    // Include the fourth lane even for a three-channel input.
    &sums[start..start + weights.len() * N + usize::from(N == 3)]
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn horizontal_sse2<const N: usize, const ALPHA: bool>(
    sums: &[f32],
    columns: &Axis,
    line: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
) {
    for (pixel, tap) in line.as_chunks_mut::<4>().0.iter_mut().zip(&columns.taps) {
        let weights = columns.weights(tap);
        // SAFETY: SSE2 is enabled, and the checked span holds every tap, including its pad.
        unsafe {
            let total = add_taps::<N>(_mm_setzero_ps(), tap_span::<N>(sums, tap, weights), weights);
            store_pixel::<N, ALPHA>(total, pixel, order, alpha, weights);
        }
    }
}

#[target_feature(enable = "sse2")]
unsafe fn add_taps<const N: usize>(mut sum: __m128, span: &[f32], weights: &[f32]) -> __m128 {
    for (i, &weight) in weights.iter().enumerate() {
        // SAFETY: SSE2 is enabled and callers pass a span with four readable floats per tap.
        let value = unsafe { _mm_loadu_ps(span.as_ptr().add(i * N)) };
        sum = _mm_add_ps(sum, _mm_mul_ps(value, _mm_set1_ps(weight)));
    }
    sum
}

#[target_feature(enable = "sse2")]
unsafe fn store_pixel<const N: usize, const ALPHA: bool>(
    sum: __m128,
    pixel: &mut [u8],
    order: [usize; 4],
    alpha: Option<f32>,
    weights: &[f32],
) {
    if ALPHA {
        let mut values = [0.; 4];
        // SAFETY: SSE2 is enabled and values has four writable floats.
        unsafe { _mm_storeu_ps(values.as_mut_ptr(), sum) };
        for c in 0..3 {
            pixel[order[c]] = straight(values[c], values[3]);
        }
        pixel[order[3]] = byte(values[3]);
        return;
    }
    let sum = _mm_min_ps(_mm_max_ps(sum, _mm_setzero_ps()), _mm_set1_ps(255.));
    let truncated = _mm_cvttps_epi32(sum);
    // Compare the fraction to 0.5 so values just below a tie stay below it.
    let fraction = _mm_sub_ps(sum, _mm_cvtepi32_ps(truncated));
    let round_up = _mm_and_si128(
        _mm_castps_si128(_mm_cmpge_ps(fraction, _mm_set1_ps(0.5))),
        _mm_set1_epi32(1),
    );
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
