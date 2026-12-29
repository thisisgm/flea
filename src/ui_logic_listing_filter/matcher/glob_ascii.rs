//! Case-insensitive byte matching for ASCII wildcard queries.

use super::super::steps;
use super::Run;

pub(super) struct AsciiGlob {
    parts: Vec<Part>,
    leading_star: bool,
}

struct Part {
    len: usize,
    leading: usize,
    trailing: usize,
    search: Search,
}

enum Search {
    Short(Vec<u8>),
    Literal { bytes: Vec<u8>, failure: Vec<usize> },
    Mask(QuestionMask),
}

impl Part {
    fn new(part: &str) -> Self {
        let stripped = part.trim_start_matches('?');
        let middle = stripped.trim_end_matches('?');
        let leading = part.len() - stripped.len();
        let trailing = stripped.len() - middle.len();
        let bytes = middle.to_ascii_lowercase().into_bytes();
        let search = if bytes.contains(&b'?') {
            Search::Mask(QuestionMask::new(&bytes))
        } else if bytes.len() <= 4 {
            Search::Short(bytes)
        } else {
            let mut failure = vec![0; bytes.len()];
            for at in 1..bytes.len() {
                let mut matched = failure[at - 1];
                while matched > 0 && bytes[at] != bytes[matched] {
                    matched = failure[matched - 1];
                }
                failure[at] = matched + usize::from(bytes[at] == bytes[matched]);
            }
            Search::Literal { bytes, failure }
        };
        Self {
            len: part.len(),
            leading,
            trailing,
            search,
        }
    }

    fn find(&self, hay: &[u8]) -> Option<usize> {
        steps(1);
        if self.len > hay.len() {
            return None;
        }
        // An edge '?' needs room but never inspects a byte. The slice offset cancels the leading '?'.
        let hay = &hay[self.leading..hay.len() - self.trailing];
        match &self.search {
            Search::Short(bytes) => find_short(hay, bytes),
            Search::Literal { bytes, failure } => find_literal(hay, bytes, failure),
            Search::Mask(mask) => mask.find(hay),
        }
    }

    fn literal_tail_matches(&self, hay: &[u8]) -> bool {
        if self.leading != 0 || self.trailing != 0 || self.len > hay.len() {
            return false;
        }
        let literal = match &self.search {
            Search::Short(bytes) | Search::Literal { bytes, .. } => bytes,
            Search::Mask(_) => return false,
        };
        same_ascii(&hay[hay.len() - self.len..], literal)
    }
}

fn same_ascii(hay: &[u8], literal: &[u8]) -> bool {
    hay.iter().zip(literal).all(|(byte, expected)| {
        steps(1);
        byte.eq_ignore_ascii_case(expected)
    })
}

// The fixed short-literal cutoff limits verification to three comparisons per candidate.
fn find_short(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let Some((&first, rest)) = needle.split_first() else {
        return Some(0);
    };
    let starts = &hay[..=hay.len() - needle.len()];
    let mut scanned = 0;
    for at in memchr::memchr2_iter(first, first.to_ascii_uppercase(), starts) {
        steps(at + 1 - scanned);
        scanned = at + 1;
        if same_ascii(&hay[at + 1..at + needle.len()], rest) {
            return Some(at);
        }
    }
    steps(starts.len() - scanned);
    None
}

fn find_literal(hay: &[u8], needle: &[u8], failure: &[usize]) -> Option<usize> {
    let mut matched = 0;
    for (at, byte) in hay.iter().enumerate() {
        loop {
            steps(1);
            if byte.eq_ignore_ascii_case(&needle[matched]) {
                matched += 1;
                if matched == needle.len() {
                    return Some(at + 1 - matched);
                }
                break;
            }
            if matched == 0 {
                break;
            }
            matched = failure[matched - 1];
        }
    }
    None
}

// Shift-And keeps every viable start in flight. One word tests up to 128 positions together.
struct QuestionMask {
    words: Vec<[u128; 128]>,
    len: usize,
}

impl QuestionMask {
    fn new(bytes: &[u8]) -> Self {
        let mut words = vec![[0; 128]; bytes.len().div_ceil(128)];
        for (position, &byte) in bytes.iter().enumerate() {
            let mask = &mut words[position / 128];
            let bit = 1 << (position % 128);
            if byte == b'?' {
                for entry in mask {
                    *entry |= bit;
                }
            } else {
                mask[usize::from(byte)] |= bit;
                mask[usize::from(byte.to_ascii_uppercase())] |= bit;
            }
        }
        Self {
            words,
            len: bytes.len(),
        }
    }

    fn find(&self, hay: &[u8]) -> Option<usize> {
        let mut inline = [0; 2];
        let mut heap;
        // Two words cover ordinary filesystem names. Longer inputs keep the same matching rules.
        let state = match inline.get_mut(..self.words.len()) {
            Some(state) => state,
            None => {
                heap = vec![0u128; self.words.len()];
                &mut heap
            }
        };
        let last = (self.len - 1) / 128;
        let matched = 1 << ((self.len - 1) % 128);
        for (at, &byte) in hay.iter().enumerate() {
            let mut carry = 1;
            for (active, mask) in state.iter_mut().zip(&self.words) {
                steps(1);
                let next = *active >> 127;
                *active = ((*active << 1) | carry) & mask[usize::from(byte)];
                carry = next;
            }
            if state[last] & matched != 0 {
                return Some(at + 1 - self.len);
            }
        }
        None
    }
}

impl AsciiGlob {
    pub(super) fn new(query: &str) -> Self {
        let parts = query
            .split('*')
            .filter(|part| !part.is_empty())
            .map(Part::new)
            .collect();
        Self {
            parts,
            leading_star: query.starts_with('*'),
        }
    }

    pub(super) fn holds(&self, hay: &[u8]) -> bool {
        if let [part] = self.parts.as_slice()
            && part.literal_tail_matches(hay)
        {
            return true;
        }
        self.exact(hay).is_some()
    }

    pub(super) fn exact(&self, hay: &[u8]) -> Option<Run> {
        let Some((first, rest)) = self.parts.split_first() else {
            steps(1);
            return Some(Run { start: 0, len: 0 });
        };
        let at = first.find(hay)?;
        let end = at + first.len;
        let end = end + glob_prefix_ascii(&hay[end..], rest)?;
        let start = if self.leading_star { 0 } else { at };
        Some(Run {
            start,
            len: end - start,
        })
    }
}

// Each part follows a star. Completing it at the earliest byte leaves every later match available.
fn glob_prefix_ascii(mut hay: &[u8], parts: &[Part]) -> Option<usize> {
    let len = hay.len();
    for part in parts {
        let at = part.find(hay)?;
        hay = &hay[at + part.len..];
    }
    Some(len - hay.len())
}
