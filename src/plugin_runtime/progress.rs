//! Read counts from the JSON token before floating-point rounding can hide a fraction.
use super::{Json, MAX_MESSAGE};

pub(super) fn count(value: &Json) -> Option<u64> {
    let Json::Num(raw) = value else {
        return None;
    };
    if raw.starts_with('-') {
        return None;
    }
    let (mantissa, exponent) = match raw.split_once(['e', 'E']) {
        Some((base, power)) => (base, power.parse::<i32>().ok()?),
        None => (raw.as_str(), 0),
    };
    // No decimal point can shift farther within a single progress frame.
    if exponent.unsigned_abs() as usize > MAX_MESSAGE {
        return None;
    }
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = whole.bytes().chain(fraction.bytes());
    let shift = exponent - fraction.len() as i32;

    // Every digit shifted to the right of the decimal point must be zero.
    let discard = (-shift).max(0) as usize;
    if digits.by_ref().rev().take(discard).any(|d| d != b'0') {
        return None;
    }
    let count = digits.try_fold(0u64, |n, digit| {
        n.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
    })?;
    if count == 0 {
        return Some(0);
    }
    let count = count.checked_mul(10u64.checked_pow(shift.max(0) as u32)?)?;
    (count <= 9_000_000_000_000_000).then_some(count)
}
