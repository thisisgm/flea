use super::{CLASS_COUNT, Group, GroupMask, Kernel};

pub(super) fn detect() -> Kernel {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            avx2
        } else {
            sse2
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        neon
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    scalar
}

// Each plane marks names missing at least one, two, or three distinct query letters.
macro_rules! filter {
    ($load:expr, $required:expr, $editable:expr, $budget:expr, $full:expr, $zero:expr,
     $and:expr, $andnot:expr, $or:expr, $empty:expr) => {{
        let full = $full;
        let unknown = $load(CLASS_COUNT);
        let mut present = full;
        for &class in $required {
            present = $and(present, $load(class));
            if $empty(present) {
                break;
            }
        }
        if !$empty(present) && $editable.len() > $budget {
            let (mut one, mut two) = ($zero, $zero);
            if $budget == 1 {
                for &class in $editable {
                    let column = $load(class);
                    two = $or(two, $andnot(column, one));
                    one = $or(one, $andnot(column, full));
                }
                present = $andnot(two, present);
            } else {
                let mut three = $zero;
                for &class in $editable {
                    let column = $load(class);
                    three = $or(three, $andnot(column, two));
                    two = $or(two, $andnot(column, one));
                    one = $or(one, $andnot(column, full));
                }
                present = $andnot(three, present);
            }
        }
        $or(present, unknown)
    }};
}

#[cfg(any(test, not(any(target_arch = "x86_64", target_arch = "aarch64"))))]
pub(super) fn scalar(group: &Group, required: &[usize], editable: &[usize], budget: usize) -> GroupMask {
    std::array::from_fn(|lane| {
        let load = |class: usize| group.0[class][lane];
        filter!(load, required, editable, budget, u64::MAX, 0,
            (|a, b| a & b), (|a: u64, b| !a & b), (|a, b| a | b), (|a| a == 0))
    })
}

#[cfg(target_arch = "x86_64")]
use std::arch::x86_64::*;

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn avx2(group: &Group, required: &[usize], editable: &[usize], budget: usize) -> GroupMask {
    // SAFETY: Each column is 32-byte aligned and initialized, and the caller checked AVX2.
    unsafe {
        let load = |class: usize| _mm256_load_si256(group.0[class].as_ptr().cast());
        let full = _mm256_set1_epi64x(-1);
        let zero = _mm256_setzero_si256();
        let word = filter!(load, required, editable, budget, full, zero,
            _mm256_and_si256, _mm256_andnot_si256, _mm256_or_si256,
            (|a| _mm256_testz_si256(a, a) != 0));
        let mut mask = [0; 4];
        _mm256_storeu_si256(mask.as_mut_ptr().cast(), word);
        mask
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(super) unsafe fn sse2(group: &Group, required: &[usize], editable: &[usize], budget: usize) -> GroupMask {
    // SAFETY: Both halves of each column are 16-byte aligned and initialized, and SSE2 is baseline.
    unsafe {
        let mut mask = [0u64; 4];
        for (half, dest) in mask.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let load = |class: usize| _mm_load_si128(group.0[class].as_ptr().add(half * 2).cast());
            let full = _mm_set1_epi64x(-1);
            let zero = _mm_setzero_si128();
            let word = filter!(load, required, editable, budget, full, zero,
                _mm_and_si128, _mm_andnot_si128, _mm_or_si128,
                (|a| _mm_movemask_epi8(_mm_cmpeq_epi8(a, zero)) == 0xffff));
            _mm_storeu_si128(dest.as_mut_ptr().cast(), word);
        }
        mask
    }
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
unsafe fn neon(group: &Group, required: &[usize], editable: &[usize], budget: usize) -> GroupMask {
    use std::arch::aarch64::*;
    // SAFETY: Both halves of each column hold two initialized u64s, and NEON is baseline.
    unsafe {
        let mut mask = [0u64; 4];
        for (half, dest) in mask.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let load = |class: usize| vld1q_u64(group.0[class].as_ptr().add(half * 2));
            let full = vdupq_n_u64(u64::MAX);
            let zero = vdupq_n_u64(0);
            let word = filter!(load, required, editable, budget, full, zero,
                vandq_u64, (|a, b| vbicq_u64(b, a)), vorrq_u64,
                (|a| vgetq_lane_u64::<0>(a) | vgetq_lane_u64::<1>(a) == 0));
            vst1q_u64(dest.as_mut_ptr(), word);
        }
        mask
    }
}
