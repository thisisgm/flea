// Letter presence is a rejection filter only; unknown bytes always keep the candidate.
pub(crate) const UNKNOWN: u64 = 1 << 63;
pub(super) const LITERALS: u64 = ((1 << 16) - 1) << 26;

pub(super) const CLASS_COUNT: usize = 42;

pub(super) fn set_bits(mut bits: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if bits == 0 {
            return None;
        }
        let bit = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        Some(bit)
    })
}

const LUT: [u64; 256] = {
    let mut table = [UNKNOWN; 256];
    let mut i = 0;
    while i < table.len() {
        let byte = i as u8;
        table[i] = match byte.to_ascii_lowercase() {
            b'a'..=b'z' => 1 << (byte.to_ascii_lowercase() - b'a'),
            b'0'..=b'9' => 1 << (26 + byte - b'0'),
            b'/' => 1 << 36,
            b'-' => 1 << 37,
            b'_' => 1 << 38,
            b'.' => 1 << 39,
            b' ' => 1 << 40,
            b'+' => 1 << 41,
            _ => UNKNOWN,
        };
        i += 1;
    }
    table
};

pub(crate) fn mask(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |bits, &byte| bits | LUT[byte as usize])
}

pub(crate) fn possible(query: u64, candidate: u64, edits: usize) -> bool {
    if (query | candidate) & UNKNOWN != 0 {
        return true;
    }
    let missing = query & !candidate;
    missing & LITERALS == 0 && missing.count_ones() as usize <= edits
}

#[cfg(test)]
mod tests {
    use super::{mask, UNKNOWN};

    #[test]
    fn search_bits_lut_matches_scalar_for_every_byte() {
        for byte in 0..=u8::MAX {
            let lower = byte.to_ascii_lowercase();
            let expected = match lower {
                b'a'..=b'z' => 1 << (lower - b'a'),
                b'0'..=b'9' => 1 << (26 + byte - b'0'),
                b'/' => 1 << 36,
                b'-' => 1 << 37,
                b'_' => 1 << 38,
                b'.' => 1 << 39,
                b' ' => 1 << 40,
                b'+' => 1 << 41,
                _ => UNKNOWN,
            };
            assert_eq!(mask(&[byte]), expected, "byte {byte:#04x}");
        }
    }
}
