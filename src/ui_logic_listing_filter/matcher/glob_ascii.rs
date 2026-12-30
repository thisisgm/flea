//! Case-insensitive byte matching for ASCII wildcard queries.

use super::super::steps;
use super::Run;

#[path = "glob_mask.rs"]
mod mask;
use mask::{QuestionMask, INLINE_WORDS, MAX_MASK_WORDS};

pub(super) struct AsciiGlob {
    parts: Vec<Part>,
    leading_star: bool,
    scratch: Vec<u128>,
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
    fn new(part: &str, words_left: &mut usize) -> Option<Self> {
        let stripped = part.trim_start_matches('?');
        let middle = stripped.trim_end_matches('?');
        let leading = part.len() - stripped.len();
        let trailing = stripped.len() - middle.len();
        let bytes = middle.to_ascii_lowercase().into_bytes();
        let search = if bytes.contains(&b'?') {
            let words = bytes.len().div_ceil(u128::BITS as usize);
            *words_left = words_left.checked_sub(words)?;
            Search::Mask(QuestionMask::new(&bytes, words))
        } else if bytes.len() < 3
            || (bytes.len() <= 4 && !bytes[1..bytes.len() - 1].contains(&bytes[0]))
        {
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
        Some(Self {
            len: part.len(),
            leading,
            trailing,
            search,
        })
    }

    fn find(&self, hay: &[u8], scratch: &mut [u128]) -> Option<usize> {
        steps(1);
        if self.len > hay.len() {
            return None;
        }
        // An edge '?' needs room but never inspects a byte. The slice offset cancels the leading '?'.
        let hay = &hay[self.leading..hay.len() - self.trailing];
        match &self.search {
            Search::Short(bytes) => find_short(hay, bytes),
            Search::Literal { bytes, failure } => find_literal(hay, bytes, failure),
            Search::Mask(mask) => mask.find(hay, scratch),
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

// The first byte is absent from the interior, so only the mismatch can overlap the next verification.
fn find_short(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let Some((&first, rest)) = needle.split_first() else {
        return Some(0);
    };
    let starts = &hay[..=hay.len() - needle.len()];
    let mut scanned = 0;
    #[cfg(kani)]
    let candidates = proofs::candidate_offsets(starts, first);
    #[cfg(not(kani))]
    let candidates = memchr::memchr2_iter(first, first.to_ascii_uppercase(), starts);
    for at in candidates {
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

impl AsciiGlob {
    pub(super) fn new(query: &str) -> Option<Self> {
        let mut words_left = MAX_MASK_WORDS;
        let mut parts = Vec::new();
        let mut scratch_words = 0;
        for text in query.split('*').filter(|part| !part.is_empty()) {
            let part = Part::new(text, &mut words_left)?;
            if let Search::Mask(mask) = &part.search
                && mask.word_count() > INLINE_WORDS
            {
                scratch_words = scratch_words.max(mask.word_count());
            }
            parts.push(part);
        }
        Some(Self {
            parts,
            leading_star: query.starts_with('*'),
            scratch: vec![0; scratch_words],
        })
    }

    pub(super) fn holds(&mut self, hay: &[u8]) -> bool {
        if let [part] = self.parts.as_slice()
            && part.literal_tail_matches(hay)
        {
            return true;
        }
        self.exact(hay).is_some()
    }

    pub(super) fn exact(&mut self, hay: &[u8]) -> Option<Run> {
        let Some((first, rest)) = self.parts.split_first() else {
            steps(1);
            return Some(Run { start: 0, len: 0 });
        };
        let at = first.find(hay, &mut self.scratch)?;
        let end = at + first.len;
        let end = end + glob_prefix_ascii(&hay[end..], rest, &mut self.scratch)?;
        let start = if self.leading_star { 0 } else { at };
        Some(Run {
            start,
            len: end - start,
        })
    }
}

// Each part follows a star. Completing it at the earliest byte leaves every later match available.
fn glob_prefix_ascii(mut hay: &[u8], parts: &[Part], scratch: &mut [u128]) -> Option<usize> {
    let len = hay.len();
    for part in parts {
        let at = part.find(hay, scratch)?;
        hay = &hay[at + part.len..];
    }
    Some(len - hay.len())
}

#[cfg(kani)]
#[path = "glob_ascii_proofs.rs"]
mod proofs;
