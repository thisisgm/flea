use super::{accumulate_scalar, downsample_row_rgb, downsample_row_rgba, Span};

#[cfg(target_arch = "aarch64")]
#[path = "scale_simd_neon.rs"]
mod neon;
#[cfg(target_arch = "x86_64")]
#[path = "scale_simd_x86.rs"]
mod x86;

type RgbSampler = fn(&[u8], &[Span], &mut [f32]);

#[derive(Clone, Copy, Debug)]
pub(super) enum Kernel {
    #[cfg(any(test, not(target_arch = "aarch64")))]
    Scalar,
    #[cfg(target_arch = "x86_64")]
    Sse2,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    #[cfg(target_arch = "aarch64")]
    Neon,
}

impl Kernel {
    pub(super) fn detect() -> Self {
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
                if is_x86_feature_detected!("sse2") {
                    return Self::Sse2;
                }
            }
            Self::Scalar
        }
    }

    pub(super) fn rgb_sampler(self, _spans: &[Span]) -> RgbSampler {
        match self {
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 if _spans.iter().any(|span| span.end - span.start >= 6) => {
                // Two pixels are weighted edges. A 24-byte block needs eight more pixels.
                if _spans.iter().all(|span| span.end - span.start >= 10) {
                    // SAFETY: AVX2 was detected, and the span slices are checked by the row sampler.
                    return |row, spans, dst| unsafe { x86::rgb_avx2::<true>(row, spans, dst) };
                }
                // SAFETY: AVX2 was detected, and the span slices are checked by the row sampler.
                |row, spans, dst| unsafe { x86::rgb_avx2::<false>(row, spans, dst) }
            }
            #[cfg(target_arch = "aarch64")]
            Self::Neon => |row, spans, dst| downsample_row_rgb(row, spans, dst, neon::sum_rgb),
            #[cfg(any(test, not(target_arch = "aarch64")))]
            _ => |row, spans, dst| downsample_row_rgb(row, spans, dst, sum_rgb_scalar),
        }
    }

    pub(super) fn rgba(self, row: &[u8], spans: &[Span], dst: &mut [f32]) {
        match self {
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 => {
                // SAFETY: AVX2 was detected, and the span slices are checked by the row sampler.
                unsafe { x86::rgba_avx2(row, spans, dst) };
            }
            #[cfg(target_arch = "x86_64")]
            Self::Sse2 => {
                // SAFETY: SSE2 was detected, and the span slices are checked by the row sampler.
                unsafe { x86::rgba_sse2(row, spans, dst) };
            }
            #[cfg(target_arch = "aarch64")]
            Self::Neon => downsample_row_rgba(row, spans, dst, neon::sum_rgba),
            #[cfg(any(test, not(target_arch = "aarch64")))]
            Self::Scalar => downsample_row_rgba(row, spans, dst, sum_rgba_scalar),
        }
    }

    pub(super) fn accumulate(self, acc: &mut [f32], row: &[f32], weight: f32) {
        match self {
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 => {
                // SAFETY: AVX2 was detected.
                unsafe { x86::accumulate_avx2(acc, row, weight) };
            }
            #[cfg(target_arch = "x86_64")]
            Self::Sse2 => {
                // SAFETY: SSE2 was detected.
                unsafe { x86::accumulate_sse2(acc, row, weight) };
            }
            #[cfg(target_arch = "aarch64")]
            Self::Neon => neon::accumulate(acc, row, weight),
            #[cfg(any(test, not(target_arch = "aarch64")))]
            Self::Scalar => accumulate_scalar(acc, row, weight),
        }
    }

    #[cfg(test)]
    pub(super) fn available() -> Vec<Self> {
        let mut kernels = vec![Self::Scalar];
        #[cfg(target_arch = "x86_64")]
        {
            if is_x86_feature_detected!("sse2") {
                kernels.push(Self::Sse2);
            }
            if is_x86_feature_detected!("avx2") {
                kernels.push(Self::Avx2);
            }
        }
        #[cfg(target_arch = "aarch64")]
        kernels.push(Self::Neon);
        kernels
    }
}

fn sum_rgb_scalar(src: &[u8]) -> [u32; 3] {
    let mut sum = [0; 3];
    for &[r, g, b] in src.as_chunks::<3>().0 {
        sum[0] += u32::from(r);
        sum[1] += u32::from(g);
        sum[2] += u32::from(b);
    }
    sum
}

fn sum_rgba_scalar(src: &[u8]) -> [u64; 4] {
    let mut sum = [0; 4];
    for &[r, g, b, a] in src.as_chunks::<4>().0 {
        let alpha = u64::from(a);
        sum[0] += u64::from(r) * alpha;
        sum[1] += u64::from(g) * alpha;
        sum[2] += u64::from(b) * alpha;
        sum[3] += alpha;
    }
    sum
}

// This bounds each premultiplied channel sum even for a completely opaque white row.
const MAX_RGBA_SPAN: usize = (u32::MAX / (255 * 255)) as usize;
