use super::ascii::Text;
use super::{Matcher, BASENAME_BONUS, BOUNDARY_BONUS, EXACT, LOOSE, PREFIX, RUN_BONUS};

pub(super) const START_BONUS: i32 = 16;
const WORD_GAP_CAP: usize = 7;
const SHORT_NAME_FLOOR: usize = 16;
const SHORT_NAME_SLACK: usize = 3;
const COMPLETION_LENGTH_STEP: usize = 4;
const COMPACT_RANGE: usize = 64;
const ACRONYM_BOUNDARY_WEIGHT: i32 = 3;
const ACRONYM_MIN_LENGTH: usize = 3;
const STEM_SPAN_DIVISOR: usize = 3;
const STEM_SPAN_FLOOR: usize = 2;

pub(super) fn acronym_len(len: usize) -> bool {
    len >= ACRONYM_MIN_LENGTH
}

// Cap the basename gap cost separately within each word.
pub(super) fn gap_step(boundary: bool, word_age: &mut usize) -> i32 {
    if boundary {
        *word_age = 0;
    }
    *word_age += 1;
    i32::from(*word_age <= WORD_GAP_CAP)
}

impl Matcher {
    pub(super) fn prefix_score(&self, text: impl Text) -> i32 {
        if text.len() == self.needle.len() {
            return EXACT;
        }
        self.compact(PREFIX, text.len())
    }

    pub(super) fn compact(&self, tier: i32, len: usize) -> i32 {
        if self.needle.first() == Some(&'.') {
            return tier;
        }
        // Tie short completions so nearby matches keep their position.
        let short = SHORT_NAME_FLOOR.max(self.needle.len() + SHORT_NAME_SLACK);
        let penalty = len
            .saturating_sub(short)
            .div_ceil(COMPLETION_LENGTH_STEP)
            .min(COMPACT_RANGE);
        tier + (COMPACT_RANGE - penalty) as i32
    }

    // Anchor both CamelCase chunks to word starts and reach into the final word.
    pub(super) fn acronym_score(&self, name: impl Text) -> Option<i32> {
        let split = self.abbreviation?;
        if name.len() <= self.needle.len()
            || !(0..split).all(|at| name.lower(at) == self.needle[at])
        {
            return None;
        }
        for start in split..name.len() - 1 {
            if !name.boundary(start) || name.lower(start) != self.needle[split] {
                continue;
            }
            let end = (start + 1..name.len())
                .find(|&at| name.boundary(at) || !name.alphabetic(at))
                .unwrap_or(name.len());
            let middle = start + (end - start).div_ceil(2);
            if (middle..end).any(|at| at > start && name.lower(at) == self.needle[split + 1]) {
                return Some(
                    START_BONUS
                        + ACRONYM_BOUNDARY_WEIGHT * BOUNDARY_BONUS
                        + self.needle.len() as i32 * BASENAME_BONUS
                        + (split - 1) as i32 * RUN_BONUS,
                );
            }
        }
        None
    }

    pub(crate) fn extension_query(&self) -> bool {
        self.span.is_some()
    }

    pub(super) fn loose_score(&self, text: impl Text) -> Option<i32> {
        let span = self.span?;
        if text.len() <= span {
            return None;
        }
        for start in 0..=text.len() - self.needle.len() {
            if text.lower(start) != self.needle[0] {
                continue;
            }
            let mut at = 1;
            for pos in start + 1..text.len().min(start + span) {
                if text.lower(pos) == self.needle[at] {
                    at += 1;
                    if at == self.needle.len() {
                        return None;
                    }
                }
            }
        }
        Some(LOOSE)
    }
}

// An explicit extension limits how far a basename subsequence can stretch.
pub(super) fn span_limit(needle: &[char], budget: usize) -> Option<usize> {
    let dot = needle.iter().rposition(|&c| c == '.')?;
    (budget > 0
        && dot > 0
        && !needle.contains(&'/')
        && !needle[dot + 1..].is_empty()
        && needle[dot + 1..].iter().all(|c| c.is_ascii_alphabetic()))
    .then(|| needle.len() + (dot / STEM_SPAN_DIVISOR).max(STEM_SPAN_FLOOR))
}

pub(super) fn abbreviation_split(query: &str) -> Option<usize> {
    let bytes = query.as_bytes();
    let split = bytes.len().checked_sub(2)?;
    (split >= 2
        && bytes[0].is_ascii_uppercase()
        && bytes[1..split].iter().all(u8::is_ascii_lowercase)
        && bytes[split].is_ascii_uppercase()
        && bytes[split + 1].is_ascii_lowercase())
    .then_some(split)
}
