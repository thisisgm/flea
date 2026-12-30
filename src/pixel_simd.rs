//! Pixel operations on straight RGB(A) buffers. Incomplete pixels are ignored.

#[cfg(target_arch = "aarch64")]
#[path = "pixel_simd_neon.rs"]
mod neon;
#[cfg(target_arch = "x86_64")]
#[path = "pixel_simd_x86.rs"]
mod x86;

use std::mem::MaybeUninit;

#[derive(Clone, Copy)]
enum Kernel {
    #[cfg(any(test, not(target_arch = "aarch64")))]
    Scalar,
    #[cfg(target_arch = "x86_64")]
    Sse2,
    #[cfg(target_arch = "x86_64")]
    Ssse3,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl Kernel {
    fn detect() -> Self {
        #[cfg(target_arch = "aarch64")]
        {
            Self::Neon
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            #[cfg(target_arch = "x86_64")]
            {
                if is_x86_feature_detected!("avx2") {
                    return Self::Avx2;
                }
                if is_x86_feature_detected!("ssse3") {
                    return Self::Ssse3;
                }
                if is_x86_feature_detected!("sse2") {
                    return Self::Sse2;
                }
            }
            Self::Scalar
        }
    }

    fn swizzle_rgba(self, pixels: &mut [u8]) {
        // SAFETY: Detection guarantees the features needed by the selected kernel.
        unsafe {
            match self {
                #[cfg(target_arch = "x86_64")]
                Self::Avx2 => x86::swizzle_avx2(pixels),
                #[cfg(target_arch = "x86_64")]
                Self::Ssse3 => x86::swizzle_ssse3(pixels),
                #[cfg(target_arch = "aarch64")]
                Self::Neon => neon::swizzle(pixels),
                #[cfg(not(target_arch = "aarch64"))]
                _ => swizzle_scalar::<4>(pixels),
                #[cfg(all(test, target_arch = "aarch64"))]
                Self::Scalar => swizzle_scalar::<4>(pixels),
            }
        }
    }

    fn swizzle_rgb(self, pixels: &mut [u8]) {
        match self {
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 | Self::Ssse3 if is_x86_feature_detected!("ssse3") => {
                // SAFETY: SSSE3 was detected above.
                unsafe { x86::swizzle_rgb(pixels) };
            }
            #[cfg(target_arch = "aarch64")]
            Self::Neon => {
                // SAFETY: NEON is part of baseline AArch64.
                unsafe { neon::swizzle_rgb(pixels) };
            }
            #[cfg(any(test, not(target_arch = "aarch64")))]
            _ => swizzle_scalar::<3>(pixels),
        }
    }

    fn expand(self, src: &[u8], dst: &mut [[MaybeUninit<u8>; 4]]) {
        // SAFETY: Detection guarantees the selected CPU features; dst has one slot per RGB pixel.
        unsafe {
            match self {
                #[cfg(target_arch = "x86_64")]
                Self::Avx2 => x86::expand_avx2(src, dst),
                #[cfg(target_arch = "x86_64")]
                Self::Ssse3 => x86::expand_ssse3(src, dst),
                #[cfg(target_arch = "aarch64")]
                Self::Neon => neon::expand(src, dst),
                #[cfg(not(target_arch = "aarch64"))]
                _ => expand_scalar(src, dst),
                #[cfg(all(test, target_arch = "aarch64"))]
                Self::Scalar => expand_scalar(src, dst),
            }
        }
    }

    fn has_transparency(self, pixels: &[u8]) -> bool {
        // SAFETY: Detection guarantees the features needed by the selected kernel.
        unsafe {
            match self {
                #[cfg(target_arch = "x86_64")]
                Self::Avx2 => x86::has_transparency_avx2(pixels),
                #[cfg(target_arch = "x86_64")]
                Self::Ssse3 | Self::Sse2 => x86::has_transparency_sse2(pixels),
                #[cfg(target_arch = "aarch64")]
                Self::Neon => neon::has_transparency(pixels),
                #[cfg(any(test, not(target_arch = "aarch64")))]
                Self::Scalar => transparency_scalar(pixels),
            }
        }
    }

    fn fade(self, pixels: &mut [u8], factor: f32) {
        if !factor.is_finite() || factor < 0. {
            return fade_scalar(pixels, factor);
        }
        // SAFETY: Detection guarantees the features needed by the selected kernel.
        unsafe {
            match self {
                #[cfg(target_arch = "x86_64")]
                Self::Avx2 => x86::fade_avx2(pixels, factor),
                #[cfg(target_arch = "x86_64")]
                Self::Ssse3 | Self::Sse2 => x86::fade_sse2(pixels, factor),
                #[cfg(target_arch = "aarch64")]
                Self::Neon => neon::fade(pixels, factor),
                #[cfg(any(test, not(target_arch = "aarch64")))]
                Self::Scalar => fade_scalar(pixels, factor),
            }
        }
    }
}

/// Exchanges red and blue in each four-byte pixel, preserving alpha.
pub fn rgba_to_bgra_in_place(pixels: &mut [u8]) {
    Kernel::detect().swizzle_rgba(pixels);
}

/// Exchanges red and blue in each three-byte pixel, preserving the channel count.
pub fn swap_rgb_bgr_in_place(pixels: &mut [u8]) {
    Kernel::detect().swizzle_rgb(pixels);
}

/// Expands RGB to opaque BGRA.
pub fn rgb_to_bgra(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    append_rgb_as_bgra(src, &mut out);
    out
}

/// Expands RGB to opaque BGRA after the bytes already in `out`.
pub fn append_rgb_as_bgra(src: &[u8], out: &mut Vec<u8>) {
    let added = src.len() / 3 * 4;
    out.reserve(added);
    let len = out.len() + added;
    Kernel::detect().expand(
        src,
        out.spare_capacity_mut()[..added].as_chunks_mut::<4>().0,
    );
    // SAFETY: The matching RGB and BGRA spans initialize exactly added bytes.
    unsafe { out.set_len(len) };
}

/// Checks whether any complete four-byte pixel has alpha below 255.
pub fn has_transparency_rgba(pixels: &[u8]) -> bool {
    match pixels.get(3) {
        Some(255) => Kernel::detect().has_transparency(pixels),
        Some(_) => true,
        None => false,
    }
}

/// Multiplies straight alpha by factor, rounding and saturating to a byte.
pub fn fade_alpha_in_place(pixels: &mut [u8], factor: f32) {
    Kernel::detect().fade(pixels, factor);
}

fn swizzle_scalar<const N: usize>(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<N>().0 {
        pixel.swap(0, 2);
    }
}

fn expand_scalar(src: &[u8], dst: &mut [[MaybeUninit<u8>; 4]]) {
    for (&[r, g, b], pixel) in src.as_chunks::<3>().0.iter().zip(dst) {
        *pixel = [b, g, r, 255].map(MaybeUninit::new);
    }
}

fn transparency_scalar(pixels: &[u8]) -> bool {
    pixels.as_chunks::<4>().0.iter().any(|px| px[3] < 255)
}

fn fade_scalar(pixels: &mut [u8], factor: f32) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = (f32::from(pixel[3]) * factor).round() as u8;
    }
}

#[cfg(test)]
#[path = "pixel_simd_tests.rs"]
mod tests;
