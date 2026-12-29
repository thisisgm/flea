use super::{expand_scalar, fade_scalar, swizzle_scalar, transparency_scalar, MaybeUninit};
use std::arch::aarch64::*;

#[target_feature(enable = "neon")]
pub(super) unsafe fn swizzle(pixels: &mut [u8]) {
    const MASK: [u8; 16] = [2, 1, 0, 3, 6, 5, 4, 7, 10, 9, 8, 11, 14, 13, 12, 15];
    let (blocks, tail) = pixels.as_chunks_mut::<16>();
    // SAFETY: NEON is baseline on AArch64. The mask and complete blocks hold 16 bytes.
    unsafe {
        let mask = vld1q_u8(MASK.as_ptr());
        for block in blocks {
            let ptr = block.as_mut_ptr();
            vst1q_u8(ptr, vqtbl1q_u8(vld1q_u8(ptr), mask));
        }
    }
    swizzle_scalar::<4>(tail);
}

#[target_feature(enable = "neon")]
pub(super) unsafe fn swizzle_rgb(pixels: &mut [u8]) {
    let (blocks, tail) = pixels.as_chunks_mut::<48>();
    for block in blocks {
        // SAFETY: NEON is baseline and each interleaved block has 48 bytes.
        unsafe {
            let ptr = block.as_mut_ptr();
            let uint8x16x3_t(r, g, b) = vld3q_u8(ptr);
            vst3q_u8(ptr, uint8x16x3_t(b, g, r));
        }
    }
    swizzle_scalar::<3>(tail);
}

#[target_feature(enable = "neon")]
pub(super) unsafe fn expand(src: &[u8], dst: &mut [[MaybeUninit<u8>; 4]]) {
    let (blocks, tail) = dst.as_chunks_mut::<16>();
    // SAFETY: The matching input/output blocks hold 48 readable and 64 writable bytes.
    unsafe {
        let alpha = vdupq_n_u8(255);
        for (input, output) in src.as_chunks::<48>().0.iter().zip(blocks) {
            let uint8x16x3_t(r, g, b) = vld3q_u8(input.as_ptr());
            vst4q_u8(output.as_mut_ptr().cast(), uint8x16x4_t(b, g, r, alpha));
        }
    }
    expand_scalar(&src[(src.len() / 48) * 48..], tail);
}

#[target_feature(enable = "neon")]
pub(super) unsafe fn has_transparency(pixels: &[u8]) -> bool {
    let (blocks, tail) = pixels.as_chunks::<64>();
    for block in blocks {
        // SAFETY: NEON is baseline and each interleaved block holds 64 readable bytes.
        let alpha = unsafe { vld4q_u8(block.as_ptr()).3 };
        if vminvq_u8(alpha) < 255 {
            return true;
        }
    }
    transparency_scalar(tail)
}

#[target_feature(enable = "neon")]
pub(super) unsafe fn fade(pixels: &mut [u8], factor: f32) {
    let (blocks, tail) = pixels.as_chunks_mut::<16>();
    // SAFETY: NEON is baseline and each block has 16 readable and writable bytes.
    unsafe {
        let limit = vdupq_n_f32(255.);
        let rgb = vdupq_n_u32(0x00ff_ffff);
        for block in blocks {
            let ptr = block.as_mut_ptr();
            let bytes = vreinterpretq_u32_u8(vld1q_u8(ptr));
            let alpha = vcvtq_f32_u32(vshrq_n_u32::<24>(bytes));
            let scaled = vminq_f32(vmulq_n_f32(alpha, factor), limit);
            let rounded = vcvtaq_u32_f32(scaled);
            let result = vorrq_u32(vandq_u32(bytes, rgb), vshlq_n_u32::<24>(rounded));
            vst1q_u8(ptr, vreinterpretq_u8_u32(result));
        }
    }
    fade_scalar(tail, factor);
}
