//! Shift-And tests 128 pattern positions per state word.

use super::steps;

pub(super) const INLINE_WORDS: usize = 2;
// Each table word has 128 u128 masks. Cap the total at 32 KiB per query.
pub(super) const MAX_MASK_WORDS: usize = 16;

pub(super) struct QuestionMask {
    words: Vec<[u128; 128]>,
    bytes: Vec<u8>,
}

impl QuestionMask {
    pub(super) fn new(bytes: &[u8], words: usize) -> Self {
        let mut words = vec![[0; 128]; words];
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
            bytes: bytes.to_vec(),
        }
    }

    pub(super) fn word_count(&self) -> usize {
        self.words.len()
    }

    pub(super) fn find(&self, hay: &[u8], scratch: &mut [u128]) -> Option<usize> {
        let len = self.bytes.len();
        let last_word = self.words.len() - 1;
        let match_bit = 1 << ((len - 1) % 128);
        if last_word >= INLINE_WORDS {
            let (start, end) = self.anchor_window(hay)?;
            let at = self.find_wide(&hay[start..=end], scratch, last_word, match_bit)?;
            return Some(start + at);
        }

        let mut state = [0u128; INLINE_WORDS];
        for (at, &byte) in hay.iter().enumerate() {
            let mut carry = 1;
            for (active, mask) in state.iter_mut().zip(&self.words) {
                steps(1);
                let next = *active >> 127;
                *active = ((*active << 1) | carry) & mask[usize::from(byte)];
                carry = next;
            }
            if state[last_word] & match_bit != 0 {
                return Some(at + 1 - len);
            }
        }
        None
    }

    // A mixed segment has a fixed byte at each end. Their outermost viable positions bound the search.
    fn anchor_window(&self, hay: &[u8]) -> Option<(usize, usize)> {
        let last = self.bytes.len() - 1;
        let starts = &hay[..hay.len() - last];
        let byte = self.bytes[0];
        let start = memchr::memchr2(byte, byte.to_ascii_uppercase(), starts);
        steps(start.map_or(starts.len(), |at| at + 1));
        let first_end = start? + last;
        let ends = &hay[first_end..];
        let byte = self.bytes[last];
        let end = memchr::memrchr2(byte, byte.to_ascii_uppercase(), ends);
        steps(end.map_or(ends.len(), |at| ends.len() - at));
        Some((first_end - last, first_end + end?))
    }

    // Most misses repeat one mismatch, so later starts test that position first.
    // Once failed comparisons exceed one pattern length, packed state takes over.
    fn find_wide(
        &self,
        hay: &[u8],
        scratch: &mut [u128],
        last_word: usize,
        match_bit: u128,
    ) -> Option<usize> {
        let len = self.bytes.len();
        let mut witness = 0;
        let mut budget = len;
        for (at, window) in hay.windows(len).enumerate() {
            let viable = [0, len - 1, witness].into_iter().all(|position| {
                steps(1);
                self.accepts(position, window[position])
            });
            if !viable {
                continue;
            }
            let mismatch = window.iter().enumerate().position(|(position, &byte)| {
                steps(1);
                !self.accepts(position, byte)
            });
            let Some(position) = mismatch else {
                return Some(at);
            };
            witness = position;
            let Some(left) = budget.checked_sub(position + 1) else {
                let next = at + 1;
                let found = self.find_packed(&hay[next..], scratch, last_word, match_bit)?;
                return Some(next + found);
            };
            budget = left;
        }
        None
    }

    fn accepts(&self, position: usize, byte: u8) -> bool {
        let wanted = self.bytes[position];
        wanted == b'?' || byte.eq_ignore_ascii_case(&wanted)
    }

    fn find_packed(
        &self,
        hay: &[u8],
        state: &mut [u128],
        last_word: usize,
        match_bit: u128,
    ) -> Option<usize> {
        let mut live = 0u32;
        let last = self.bytes.len() - 1;
        let last_start = hay.len().checked_sub(self.bytes.len())?;
        for (at, &byte) in hay.iter().enumerate() {
            let mut carry = 0;
            if at <= last_start {
                steps(1);
                if self.accepts(0, byte) {
                    steps(1);
                    carry = u128::from(self.accepts(last, hay[at + last]));
                }
            }

            // Only words with old state or an incoming carry can change. The live bits also guard stale scratch.
            let mut pending = live | carry as u32;
            let mut next_live = 0;
            while pending != 0 {
                let word = pending.trailing_zeros() as usize;
                let bit = 1 << word;
                pending &= pending - 1;
                let old = if live & bit != 0 { state[word] } else { 0 };
                steps(1);
                let next = ((old << 1) | carry) & self.words[word][usize::from(byte)];
                state[word] = next;
                if next != 0 {
                    next_live |= bit;
                }
                carry = old >> 127;
                if carry != 0 && word < last_word {
                    pending |= bit << 1;
                }
            }
            live = next_live;
            if live & (1 << last_word) != 0 && state[last_word] & match_bit != 0 {
                return Some(at - last);
            }
        }
        None
    }
}

#[cfg(kani)]
#[path = "glob_mask_proofs.rs"]
mod proofs;
