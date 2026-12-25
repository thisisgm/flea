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

#[derive(Clone, Copy, Default)]
pub(crate) struct Unknown {
    pub editable: usize,
    pub literal: usize,
}

impl Unknown {
    pub(crate) fn from_mask(mask: u64) -> Self {
        Self {
            editable: usize::from(mask & UNKNOWN != 0),
            literal: 0,
        }
    }
}

pub(crate) fn mask(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |bits, &byte| bits | LUT[byte as usize])
}

pub(crate) fn char_mask(c: char) -> u64 {
    if c.is_ascii() {
        LUT[c as usize]
    } else {
        UNKNOWN
    }
}

// Summarize folded needle bits, parent prefix bits, suffix bitmasks, and unknown counts in one pass.
pub(crate) fn analyze(
    needle: &[char],
    prefix: usize,
    editable: fn(char) -> bool,
) -> (u64, u64, Vec<u64>, Unknown) {
    let mut suffix_bits = vec![0; needle.len() + 1];
    let mut parent_bits = 0;
    let mut unknown = Unknown::default();
    for (at, &c) in needle.iter().enumerate().rev() {
        let bits = char_mask(c);
        suffix_bits[at] = suffix_bits[at + 1] | bits;
        if at < prefix {
            parent_bits |= bits;
        }
        if bits & UNKNOWN != 0 {
            if editable(c) {
                unknown.editable += 1;
            } else {
                unknown.literal += 1;
            }
        }
    }
    (suffix_bits[0], parent_bits, suffix_bits, unknown)
}

pub(crate) fn possible(query: u64, candidate: u64, edits: usize) -> bool {
    possible_unknown(query, candidate, edits, Unknown::from_mask(query))
}

// A candidate without unknown bytes cannot hold a literal unknown, and pays one edit per unknown letter.
pub(crate) fn possible_unknown(
    query: u64,
    candidate: u64,
    edits: usize,
    unknown: Unknown,
) -> bool {
    if candidate & UNKNOWN != 0 {
        return true;
    }
    if unknown.literal > 0 || unknown.editable > edits {
        return false;
    }
    let missing = (query & !UNKNOWN) & !candidate;
    missing & LITERALS == 0 && missing.count_ones() as usize <= edits - unknown.editable
}

#[cfg(test)]
mod tests {
    use super::{analyze, char_mask, mask, possible, possible_unknown, Unknown, UNKNOWN};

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

    #[test]
    fn char_mask_and_unknown_possible_match_rules() {
        let mut encoded = [0; 4];
        for c in ['a', 'Z', '0', '/', '(', '\u{e9}', '\u{301}', '\u{65e5}', '\u{1f600}'] {
            assert_eq!(char_mask(c), mask(c.encode_utf8(&mut encoded).as_bytes()));
        }
        let (bits, parent_bits, suffix_bits, unknown) =
            analyze(&['c', '/', '\u{e9}', '('], 2, |c| c.is_alphabetic());
        assert_eq!(bits, mask(b"c/") | UNKNOWN);
        assert_eq!(parent_bits, mask(b"c/"));
        assert_eq!(suffix_bits[0], bits);
        assert_eq!((unknown.editable, unknown.literal), (1, 1));
        let cafe = mask(b"caf") | UNKNOWN;
        assert!(!possible(cafe, mask(b"cafe"), 0));
        assert!(possible(cafe, mask(b"cafe"), 1));
        assert!(!possible(cafe, mask(b"caxe"), 1));
        assert!(possible(cafe, mask(b"caxe") | UNKNOWN, 0));
        assert!(!possible_unknown(
            cafe,
            mask(b"cafe"),
            1,
            Unknown { editable: 2, literal: 0 },
        ));
        assert!(!possible_unknown(
            cafe,
            mask(b"cafe"),
            2,
            Unknown { editable: 0, literal: 1 },
        ));
    }
}
