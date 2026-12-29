use super::{
    accumulate_scalar, downsample_row_rgb, downsample_row_rgba, sum_rgb_scalar, sum_rgba_scalar,
    Span, MAX_RGBA_SPAN,
};
use std::arch::x86_64::*;

#[target_feature(enable = "avx2")]
pub(super) unsafe fn rgb_avx2<const WIDE: bool>(row: &[u8], spans: &[Span], dst: &mut [f32]) {
    // SAFETY: The caller detected AVX2.
    downsample_row_rgb(row, spans, dst, |src| unsafe { sum_rgb_avx2::<WIDE>(src) });
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn sum_rgb_avx2<const WIDE: bool>(src: &[u8]) -> [u32; 3] {
    if !WIDE && src.len() < 12 {
        return sum_rgb_scalar(src);
    }
    let (blocks, tail) = src.as_chunks::<24>();
    let mask = _mm_setr_epi8(0, 3, 6, 9, 1, 4, 7, 10, 2, 5, 8, 11, -1, -1, -1, -1);
    let mut vector = if !WIDE && blocks.is_empty() {
        _mm_setzero_si128()
    } else {
        let shuffle = _mm256_broadcastsi128_si256(mask);
        let mut total = _mm256_setzero_si256();
        for block in blocks {
            // SAFETY: The two loads together read the 24 bytes in this block.
            let (first, last) = unsafe {
                (
                    _mm_loadu_si128(block.as_ptr().cast()),
                    _mm_loadl_epi64(block.as_ptr().add(16).cast()),
                )
            };
            let second = _mm_alignr_epi8::<12>(last, first);
            let rgb = _mm256_set_m128i(second, first);
            let channels = _mm256_shuffle_epi8(rgb, shuffle);
            let pairs = _mm256_maddubs_epi16(channels, _mm256_set1_epi8(1));
            total = _mm256_add_epi32(total, _mm256_madd_epi16(pairs, _mm256_set1_epi16(1)));
        }
        _mm_add_epi32(
            _mm256_castsi256_si128(total),
            _mm256_extracti128_si256::<1>(total),
        )
    };
    let tail = if let Some((four, rest)) = tail.split_first_chunk::<12>() {
        // SAFETY: The two loads together read the 12 bytes in this block.
        let channels = unsafe {
            let first = _mm_loadl_epi64(four.as_ptr().cast());
            let last = _mm_cvtsi32_si128(four.as_ptr().add(8).cast::<i32>().read_unaligned());
            _mm_shuffle_epi8(_mm_unpacklo_epi64(first, last), mask)
        };
        let pairs = _mm_maddubs_epi16(channels, _mm_set1_epi8(1));
        vector = _mm_add_epi32(vector, _mm_madd_epi16(pairs, _mm_set1_epi16(1)));
        rest
    } else {
        tail
    };
    let mut sum = sum_rgb_scalar(tail);
    let mut lanes = [0u32; 4];
    // SAFETY: Lanes provides 16 writable bytes.
    unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast(), vector) };
    for (sum, partial) in sum.iter_mut().zip(lanes) {
        *sum = sum.wrapping_add(partial);
    }
    sum
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn rgba_avx2(row: &[u8], spans: &[Span], dst: &mut [f32]) {
    // SAFETY: The caller detected AVX2.
    downsample_row_rgba(row, spans, dst, |src| unsafe { sum_rgba_avx2(src) });
}

#[target_feature(enable = "avx2")]
#[inline]
unsafe fn sum_rgba_avx2(src: &[u8]) -> [u64; 4] {
    let (blocks, tail) = src.as_chunks::<32>();
    if blocks.is_empty() || src.len() / 4 > MAX_RGBA_SPAN {
        return sum_rgba_scalar(src);
    }
    let zero = _mm256_setzero_si256();
    let one = _mm256_set1_epi16(1);
    let mut total = zero;
    for block in blocks {
        // SAFETY: Each load reads a complete 16-byte half of the block.
        let (first, second) = unsafe {
            (
                _mm_loadu_si128(block.as_ptr().cast()),
                _mm_loadu_si128(block.as_ptr().add(16).cast()),
            )
        };
        for bytes in [first, second] {
            let pixels = _mm256_cvtepu8_epi16(bytes);
            let alpha = _mm256_shufflehi_epi16::<255>(_mm256_shufflelo_epi16::<255>(pixels));
            let product = _mm256_mullo_epi16(pixels, _mm256_blend_epi16::<0x88>(alpha, one));
            total = _mm256_add_epi32(total, _mm256_unpacklo_epi16(product, zero));
            total = _mm256_add_epi32(total, _mm256_unpackhi_epi16(product, zero));
        }
    }
    let result = _mm_add_epi32(
        _mm256_castsi256_si128(total),
        _mm256_extracti128_si256::<1>(total),
    );
    let mut lanes = [0u32; 4];
    // SAFETY: Lanes provides 16 writable bytes.
    unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast(), result) };
    add_tail(lanes, tail)
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn rgba_sse2(row: &[u8], spans: &[Span], dst: &mut [f32]) {
    // SAFETY: The caller detected SSE2.
    downsample_row_rgba(row, spans, dst, |src| unsafe { sum_rgba_sse2(src) });
}

#[target_feature(enable = "sse2")]
#[inline]
unsafe fn sum_rgba_sse2(src: &[u8]) -> [u64; 4] {
    let (blocks, tail) = src.as_chunks::<16>();
    if blocks.is_empty() || src.len() / 4 > MAX_RGBA_SPAN {
        return sum_rgba_scalar(src);
    }
    let zero = _mm_setzero_si128();
    let alpha_mask = _mm_set_epi16(-1, 0, 0, 0, -1, 0, 0, 0);
    let one_alpha = _mm_set_epi16(1, 0, 0, 0, 1, 0, 0, 0);
    let mut total = zero;
    for block in blocks {
        // SAFETY: Each block has 16 readable bytes.
        let bytes = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        for pixels in [
            _mm_unpacklo_epi8(bytes, zero),
            _mm_unpackhi_epi8(bytes, zero),
        ] {
            let alpha = _mm_shufflehi_epi16::<255>(_mm_shufflelo_epi16::<255>(pixels));
            let product = _mm_mullo_epi16(
                pixels,
                _mm_or_si128(_mm_andnot_si128(alpha_mask, alpha), one_alpha),
            );
            total = _mm_add_epi32(total, _mm_unpacklo_epi16(product, zero));
            total = _mm_add_epi32(total, _mm_unpackhi_epi16(product, zero));
        }
    }
    let mut lanes = [0u32; 4];
    // SAFETY: Lanes provides 16 writable bytes.
    unsafe { _mm_storeu_si128(lanes.as_mut_ptr().cast(), total) };
    add_tail(lanes, tail)
}

fn add_tail(lanes: [u32; 4], tail: &[u8]) -> [u64; 4] {
    let mut total = sum_rgba_scalar(tail);
    for (sum, partial) in total.iter_mut().zip(lanes) {
        *sum += u64::from(partial);
    }
    total
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn accumulate_avx2(acc: &mut [f32], row: &[f32], weight: f32) {
    let (blocks, tail) = acc.as_chunks_mut::<8>();
    let (rows, row_tail) = row.as_chunks::<8>();
    let weight_vec = _mm256_set1_ps(weight);
    // SAFETY: Each pair of blocks provides eight input floats and eight writable floats.
    unsafe {
        for (dst, src) in blocks.iter_mut().zip(rows) {
            let incoming = _mm256_loadu_ps(src.as_ptr());
            let prior = _mm256_loadu_ps(dst.as_ptr());
            // Keep separate operations so fractional edges retain the scalar rounding.
            let scaled = _mm256_mul_ps(incoming, weight_vec);
            _mm256_storeu_ps(dst.as_mut_ptr(), _mm256_add_ps(prior, scaled));
        }
    }
    accumulate_scalar(tail, row_tail, weight);
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn accumulate_sse2(acc: &mut [f32], row: &[f32], weight: f32) {
    let (blocks, tail) = acc.as_chunks_mut::<4>();
    let (rows, row_tail) = row.as_chunks::<4>();
    let weight_vec = _mm_set1_ps(weight);
    // SAFETY: Each pair of blocks provides four input floats and four writable floats.
    unsafe {
        for (dst, src) in blocks.iter_mut().zip(rows) {
            let incoming = _mm_loadu_ps(src.as_ptr());
            let prior = _mm_loadu_ps(dst.as_ptr());
            let scaled = _mm_mul_ps(incoming, weight_vec);
            _mm_storeu_ps(dst.as_mut_ptr(), _mm_add_ps(prior, scaled));
        }
    }
    accumulate_scalar(tail, row_tail, weight);
}
