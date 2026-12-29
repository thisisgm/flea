use super::{expand_scalar, fade_scalar, swizzle_scalar, transparency_scalar, MaybeUninit};
use std::arch::x86_64::*;

const RGBA_SHUFFLE: [i8; 16] = [2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15];
const RGB_SHUFFLE: [i8; 16] = [2, 1, 0, -1, 5, 4, 3, -1, 8, 7, 6, -1, 11, 10, 9, -1];

#[target_feature(enable = "avx2")]
pub(super) unsafe fn swizzle_avx2(pixels: &mut [u8]) {
    // SAFETY: The mask and each complete block provide the indicated unaligned load/store size.
    unsafe {
        let mask = _mm256_broadcastsi128_si256(_mm_loadu_si128(RGBA_SHUFFLE.as_ptr().cast()));
        let (blocks, tail) = pixels.as_chunks_mut::<32>();
        for block in blocks {
            let ptr = block.as_mut_ptr().cast();
            _mm256_storeu_si256(ptr, _mm256_shuffle_epi8(_mm256_loadu_si256(ptr), mask));
        }
        swizzle_scalar::<4>(tail);
    }
}

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn swizzle_ssse3(pixels: &mut [u8]) {
    // SAFETY: The mask and each complete block provide the indicated unaligned load/store size.
    unsafe {
        let mask = _mm_loadu_si128(RGBA_SHUFFLE.as_ptr().cast());
        let (blocks, tail) = pixels.as_chunks_mut::<16>();
        for block in blocks {
            let ptr = block.as_mut_ptr().cast();
            _mm_storeu_si128(ptr, _mm_shuffle_epi8(_mm_loadu_si128(ptr), mask));
        }
        swizzle_scalar::<4>(tail);
    }
}

// A complete 48-byte block contains 16 RGB pixels. The boundary shuffles pick up the red or
// blue byte of either pixel split by a 16-byte load, without issuing overlapping stores.
const fn rgb_swap_mask(output: usize, input: usize) -> [i8; 16] {
    let mut mask = [-1; 16];
    let mut i = 0;
    while i < 16 {
        let byte = output + i;
        let source = match byte % 3 {
            0 => byte + 2,
            1 => byte,
            _ => byte - 2,
        };
        if source >= input && source < input + 16 {
            mask[i] = (source - input) as i8;
        }
        i += 1;
    }
    mask
}

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn swizzle_rgb(pixels: &mut [u8]) {
    const AA: [i8; 16] = rgb_swap_mask(0, 0);
    const AB: [i8; 16] = rgb_swap_mask(0, 16);
    const BA: [i8; 16] = rgb_swap_mask(16, 0);
    const BB: [i8; 16] = rgb_swap_mask(16, 16);
    const BC: [i8; 16] = rgb_swap_mask(16, 32);
    const CB: [i8; 16] = rgb_swap_mask(32, 16);
    const CC: [i8; 16] = rgb_swap_mask(32, 32);
    let (blocks, tail) = pixels.as_chunks_mut::<48>();
    // SAFETY: The masks have 16 bytes and every full block holds three unaligned vectors.
    unsafe {
        let [aa, ab, ba, bb, bc, cb, cc] =
            [&AA, &AB, &BA, &BB, &BC, &CB, &CC].map(|mask| _mm_loadu_si128(mask.as_ptr().cast()));
        for block in blocks {
            let ptr = block.as_mut_ptr().cast::<__m128i>();
            let a = _mm_loadu_si128(ptr);
            let b = _mm_loadu_si128(ptr.add(1));
            let c = _mm_loadu_si128(ptr.add(2));
            let first = _mm_or_si128(_mm_shuffle_epi8(a, aa), _mm_shuffle_epi8(b, ab));
            let second = _mm_or_si128(
                _mm_shuffle_epi8(b, bb),
                _mm_or_si128(_mm_shuffle_epi8(a, ba), _mm_shuffle_epi8(c, bc)),
            );
            let third = _mm_or_si128(_mm_shuffle_epi8(b, cb), _mm_shuffle_epi8(c, cc));
            _mm_storeu_si128(ptr, first);
            _mm_storeu_si128(ptr.add(1), second);
            _mm_storeu_si128(ptr.add(2), third);
        }
    }
    swizzle_scalar::<3>(tail);
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn expand_avx2(src: &[u8], dst: &mut [[MaybeUninit<u8>; 4]]) {
    let (blocks, tail) = dst.as_chunks_mut::<8>();
    // SAFETY: Each input block has exactly 24 bytes and every output block holds 32 bytes.
    unsafe {
        let mask = _mm256_broadcastsi128_si256(_mm_loadu_si128(RGB_SHUFFLE.as_ptr().cast()));
        let alpha = _mm256_set1_epi32(0xff00_0000u32 as i32);
        for (input, output) in src.as_chunks::<24>().0.iter().zip(blocks) {
            let first = _mm_loadu_si128(input.as_ptr().cast());
            let last = _mm_loadl_epi64(input.as_ptr().add(16).cast());
            let second = _mm_alignr_epi8::<12>(last, first);
            let pixels = _mm256_shuffle_epi8(_mm256_set_m128i(second, first), mask);
            _mm256_storeu_si256(output.as_mut_ptr().cast(), _mm256_or_si256(pixels, alpha));
        }
    }
    expand_scalar(&src[(src.len() / 24) * 24..], tail);
}

#[target_feature(enable = "ssse3")]
pub(super) unsafe fn expand_ssse3(src: &[u8], dst: &mut [[MaybeUninit<u8>; 4]]) {
    let (blocks, tail) = dst.as_chunks_mut::<4>();
    // SAFETY: Each input block has exactly 12 bytes and every output block holds 16 bytes.
    unsafe {
        let mask = _mm_loadu_si128(RGB_SHUFFLE.as_ptr().cast());
        let alpha = _mm_set1_epi32(0xff00_0000u32 as i32);
        for (input, output) in src.as_chunks::<12>().0.iter().zip(blocks) {
            let low = _mm_loadl_epi64(input.as_ptr().cast());
            let high = _mm_cvtsi32_si128(input.as_ptr().add(8).cast::<i32>().read_unaligned());
            let pixels = _mm_shuffle_epi8(_mm_unpacklo_epi64(low, high), mask);
            _mm_storeu_si128(output.as_mut_ptr().cast(), _mm_or_si128(pixels, alpha));
        }
    }
    expand_scalar(&src[(src.len() / 12) * 12..], tail);
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn has_transparency_avx2(pixels: &[u8]) -> bool {
    let (blocks, tail) = pixels.as_chunks::<32>();
    let mask = 0x8888_8888u32 as i32;
    for block in blocks {
        // SAFETY: Each block has 32 readable bytes.
        let bytes = unsafe { _mm256_loadu_si256(block.as_ptr().cast()) };
        let opaque = _mm256_cmpeq_epi8(bytes, _mm256_set1_epi8(-1));
        if _mm256_movemask_epi8(opaque) & mask != mask {
            return true;
        }
    }
    transparency_scalar(tail)
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn has_transparency_sse2(pixels: &[u8]) -> bool {
    let (blocks, tail) = pixels.as_chunks::<16>();
    let mask = 0x8888;
    for block in blocks {
        // SAFETY: Each block has 16 readable bytes.
        let bytes = unsafe { _mm_loadu_si128(block.as_ptr().cast()) };
        let opaque = _mm_cmpeq_epi8(bytes, _mm_set1_epi8(-1));
        if _mm_movemask_epi8(opaque) & mask != mask {
            return true;
        }
    }
    transparency_scalar(tail)
}

#[target_feature(enable = "avx2")]
pub(super) unsafe fn fade_avx2(pixels: &mut [u8], factor: f32) {
    let (blocks, tail) = pixels.as_chunks_mut::<32>();
    let scale = _mm256_set1_ps(factor);
    let half = _mm256_set1_ps(0.5);
    let limit = _mm256_set1_ps(255.);
    let rgb = _mm256_set1_epi32(0x00ff_ffff);
    let one = _mm256_set1_epi32(1);
    for block in blocks {
        let ptr = block.as_mut_ptr().cast();
        // SAFETY: Each block has 32 readable and writable bytes.
        let bytes = unsafe { _mm256_loadu_si256(ptr) };
        let alpha = _mm256_cvtepi32_ps(_mm256_srli_epi32::<24>(bytes));
        let value = _mm256_min_ps(_mm256_mul_ps(alpha, scale), limit);
        let whole = _mm256_cvttps_epi32(value);
        let fraction = _mm256_sub_ps(value, _mm256_cvtepi32_ps(whole));
        let up = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_GE_OQ>(fraction, half));
        let rounded = _mm256_add_epi32(whole, _mm256_and_si256(up, one));
        let result = _mm256_or_si256(
            _mm256_and_si256(bytes, rgb),
            _mm256_slli_epi32::<24>(rounded),
        );
        // SAFETY: The same block has 32 writable bytes.
        unsafe { _mm256_storeu_si256(ptr, result) };
    }
    fade_scalar(tail, factor);
}

#[target_feature(enable = "sse2")]
pub(super) unsafe fn fade_sse2(pixels: &mut [u8], factor: f32) {
    let (blocks, tail) = pixels.as_chunks_mut::<16>();
    let scale = _mm_set1_ps(factor);
    let half = _mm_set1_ps(0.5);
    let limit = _mm_set1_ps(255.);
    let rgb = _mm_set1_epi32(0x00ff_ffff);
    let one = _mm_set1_epi32(1);
    for block in blocks {
        let ptr = block.as_mut_ptr().cast();
        // SAFETY: Each block has 16 readable and writable bytes.
        let bytes = unsafe { _mm_loadu_si128(ptr) };
        let alpha = _mm_cvtepi32_ps(_mm_srli_epi32::<24>(bytes));
        let value = _mm_min_ps(_mm_mul_ps(alpha, scale), limit);
        let whole = _mm_cvttps_epi32(value);
        let fraction = _mm_sub_ps(value, _mm_cvtepi32_ps(whole));
        let up = _mm_castps_si128(_mm_cmpge_ps(fraction, half));
        let rounded = _mm_add_epi32(whole, _mm_and_si128(up, one));
        let result = _mm_or_si128(_mm_and_si128(bytes, rgb), _mm_slli_epi32::<24>(rounded));
        // SAFETY: The same block has 16 writable bytes.
        unsafe { _mm_storeu_si128(ptr, result) };
    }
    fade_scalar(tail, factor);
}
