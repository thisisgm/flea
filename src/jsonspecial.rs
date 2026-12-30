// The first byte that ends an ordinary run in a JSON string.
#[inline]
pub(crate) fn find_json_string_special(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 16 {
        return scalar(bytes);
    }
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is baseline on x86_64. AVX2 is checked before calling its kernel.
        unsafe {
            if bytes.len() >= 32 && std::arch::is_x86_feature_detected!("avx2") {
                return avx2(bytes);
            }
            sse2(bytes)
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is baseline for Rust's AArch64 Linux target.
        unsafe { neon(bytes) }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    scalar(bytes)
}

// IPC object keys are usually short even when the remaining wire buffer is long.
#[inline]
pub(crate) fn find_string_run(bytes: &[u8]) -> usize {
    #[cfg(target_arch = "x86_64")]
    if let Some(first) = bytes.first_chunk::<16>() {
        // SAFETY: SSE2 is baseline and the first chunk holds every byte read.
        let mask = unsafe { sse2_mask(first) };
        if mask != 0 {
            return mask.trailing_zeros() as usize;
        }
        return 16 + find_json_string_special(&bytes[16..]).unwrap_or(bytes.len() - 16);
    }
    find_json_string_special(bytes).unwrap_or(bytes.len())
}

#[inline]
fn scalar(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&b| b < 0x20 || b == b'"' || b == b'\\')
}

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
unsafe fn sse2(bytes: &[u8]) -> Option<usize> {
    let (chunks, tail) = bytes.as_chunks::<16>();
    for (i, chunk) in chunks.iter().enumerate() {
        // SAFETY: SSE2 is enabled and the chunk is complete.
        let mask = unsafe { sse2_mask(chunk) };
        if mask != 0 {
            return Some(i * 16 + mask.trailing_zeros() as usize);
        }
    }
    scalar(tail).map(|at| chunks.len() * 16 + at)
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "sse2")]
unsafe fn sse2_mask(chunk: &[u8; 16]) -> i32 {
    // SAFETY: The chunk holds 16 readable bytes and the CPU supports SSE2.
    let v = unsafe { _mm_loadu_si128(chunk.as_ptr().cast()) };
    let ctrl = _mm_cmpeq_epi8(_mm_min_epu8(v, _mm_set1_epi8(31)), v);
    let quotes = _mm_cmpeq_epi8(v, _mm_set1_epi8(b'"' as i8));
    let slashes = _mm_cmpeq_epi8(v, _mm_set1_epi8(b'\\' as i8));
    _mm_movemask_epi8(_mm_or_si128(ctrl, _mm_or_si128(quotes, slashes)))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn avx2(bytes: &[u8]) -> Option<usize> {
    let (chunks, tail) = bytes.as_chunks::<32>();
    for (i, chunk) in chunks.iter().enumerate() {
        // SAFETY: A complete 32-byte chunk is readable at this address.
        let v = unsafe { _mm256_loadu_si256(chunk.as_ptr().cast()) };
        let ctrl = _mm256_cmpeq_epi8(_mm256_min_epu8(v, _mm256_set1_epi8(31)), v);
        let quotes = _mm256_cmpeq_epi8(v, _mm256_set1_epi8(b'"' as i8));
        let slashes = _mm256_cmpeq_epi8(v, _mm256_set1_epi8(b'\\' as i8));
        let mask = _mm256_movemask_epi8(_mm256_or_si256(ctrl, _mm256_or_si256(quotes, slashes)));
        if mask != 0 {
            return Some(i * 32 + mask.trailing_zeros() as usize);
        }
    }
    // SAFETY: AVX2 processors also support SSE2.
    unsafe { sse2(tail) }.map(|at| chunks.len() * 32 + at)
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn neon(bytes: &[u8]) -> Option<usize> {
    use std::arch::aarch64::*;
    let (chunks, tail) = bytes.as_chunks::<16>();
    for (i, chunk) in chunks.iter().enumerate() {
        // SAFETY: A complete 16-byte chunk is readable at this address.
        let v = unsafe { vld1q_u8(chunk.as_ptr()) };
        let ctrl = vcltq_u8(v, vdupq_n_u8(32));
        let quotes = vceqq_u8(v, vdupq_n_u8(b'"'));
        let slashes = vceqq_u8(v, vdupq_n_u8(b'\\'));
        if vmaxvq_u8(vorrq_u8(ctrl, vorrq_u8(quotes, slashes))) != 0 {
            return scalar(chunk).map(|at| i * 16 + at);
        }
    }
    scalar(tail).map(|at| chunks.len() * 16 + at)
}

#[cfg(test)]
#[path = "jsonspecial_tests.rs"]
mod tests;

#[cfg(kani)]
#[path = "jsonspecial_proofs.rs"]
mod proofs;
