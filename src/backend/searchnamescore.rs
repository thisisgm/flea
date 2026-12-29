use super::{Index, NameSlot, NO_SCORE, TYPO_LATER};
use crate::backend::searchmatch::ascii::{Bits, Own};
use crate::backend::searchmatch::{Letter, Matcher, State, WORD};
#[cfg(test)]
use crate::backend::searchmatch::{HIT_SPAN, NAME};
use crate::backend::searchnames::{GroupMask, GROUP_NAMES};
use crate::backend::searchtypo;

pub(super) struct Worker {
    letters: Vec<Letter>,
    state: State,
    edits: searchtypo::Scratch,
    bits: Box<Bits>,
}

impl Worker {
    pub(super) fn new() -> Self {
        Self {
            letters: Vec::new(),
            state: State::new(0),
            edits: searchtypo::Scratch::default(),
            bits: Box::new(Bits::new()),
        }
    }

    pub(super) fn score(
        &mut self,
        matcher: &Matcher,
        strict: Option<&Matcher>,
        index: &Index,
        jobs: &mut [(u32, i32, Own)],
    ) {
        self.state.resize(matcher.needle.len());
        for (id, score, own) in jobs {
            (*score, *own) = self.score_split(matcher, strict, index, *id);
        }
    }

    // With a strict matcher, a name it cannot score waits as TYPO_LATER; the caller checked it against the full one.
    fn score_split(
        &mut self,
        matcher: &Matcher,
        strict: Option<&Matcher>,
        index: &Index,
        id: u32,
    ) -> (i32, Own) {
        let Some(strict) = strict else {
            return self.score_one(matcher, index, id);
        };
        let (score, own) = if eligible(strict, index, id) {
            self.score_one(strict, index, id)
        } else {
            (NO_SCORE, Own::NONE)
        };
        if score == NO_SCORE {
            (TYPO_LATER, own)
        } else {
            (score, own)
        }
    }

    fn score_one(&mut self, matcher: &Matcher, index: &Index, id: u32) -> (i32, Own) {
        let (score, own) = matcher.name_own(
            index.names.get(id),
            &mut self.letters,
            &mut self.state,
            &mut self.edits,
            &mut self.bits,
        );
        let (score, own) = (score.unwrap_or(NO_SCORE), own.unwrap_or(Own::NONE));
        // The DP budget counts a scored NAME row; a deferred name's own score comes with its class read.
        #[cfg(test)]
        if (NAME - HIT_SPAN..=NAME + HIT_SPAN).contains(&score) {
            index
                .name_dp
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        (score, own)
    }

    // A whole-index pass scores its share of the name table by id, so no row is visited to find its names.
    pub(super) fn score_slots(
        &mut self,
        matcher: &Matcher,
        index: &Index,
        first: usize,
        slots: &mut [NameSlot],
        generation: u32,
        matched_groups: &mut [GroupMask],
    ) -> (usize, usize) {
        self.state.resize(matcher.needle.len());
        let filter = index
            .names
            .filter_unknown(matcher.bits, matcher.budget, matcher.unknown);
        let first_group = first / GROUP_NAMES;
        let (mut scored, mut real) = (0, 0);
        for (offset, slots) in slots.chunks_mut(GROUP_NAMES).enumerate() {
            let group = first_group + offset;
            let first = (group * GROUP_NAMES) as u32;
            let mut matched = GroupMask::default();
            for at in filter.names(group, slots.len()) {
                let id = first + at as u32;
                if !length_eligible(matcher, index, id) {
                    continue;
                }
                let (score, own) = self.score_one(matcher, index, id);
                slots[at] = NameSlot {
                    generation,
                    score,
                    own,
                };
                scored += 1;
                real += usize::from(score >= WORD);
                matched[at / 64] |= u64::from(score != NO_SCORE) << (at % 64);
            }
            if let Some(word) = matched_groups.get_mut(offset) {
                *word = matched;
            }
        }
        (scored, real)
    }

    // Names without a strict score still need the typo arm when the row pass asks for typos.
    pub(super) fn fill_slots(
        &mut self,
        matcher: &Matcher,
        index: &Index,
        first: usize,
        slots: &mut [NameSlot],
        generation: u32,
        matched_groups: &mut [GroupMask],
    ) {
        let filter = index
            .names
            .filter_unknown(matcher.bits, matcher.budget, matcher.unknown);
        let first_group = first / GROUP_NAMES;
        for (offset, slots) in slots.chunks_mut(GROUP_NAMES).enumerate() {
            let group = first_group + offset;
            let first = (group * GROUP_NAMES) as u32;
            let mut matched = GroupMask::default();
            for at in filter.names(group, slots.len()) {
                let id = first + at as u32;
                let slot = &mut slots[at];
                if slot.current_score(generation).is_none() && length_eligible(matcher, index, id) {
                    let score = self.score_typo(matcher, index, id);
                    if score != NO_SCORE {
                        *slot = NameSlot {
                            generation,
                            score,
                            own: Own::NONE,
                        };
                        matched[at / 64] |= 1 << (at % 64);
                    }
                }
            }
            if let Some(words) = matched_groups.get_mut(offset) {
                for (word, added) in words.iter_mut().zip(matched) {
                    *word |= added;
                }
            }
        }
    }

    pub(super) fn fill(&mut self, matcher: &Matcher, index: &Index, jobs: &mut [(u32, i32, Own)]) {
        for (id, score, _) in jobs {
            *score = self.score_typo(matcher, index, *id);
        }
    }

    fn score_typo(&mut self, matcher: &Matcher, index: &Index, id: u32) -> i32 {
        matcher
            .typo_bytes(index.names.get(id), &mut self.letters, &mut self.edits)
            .unwrap_or(NO_SCORE)
    }
}

// The bit and length gates a name passes before its scorer runs.
pub(super) fn eligible(matcher: &Matcher, index: &Index, id: u32) -> bool {
    matcher.possible(index.names.bits(id as usize), matcher.budget)
        && length_eligible(matcher, index, id)
}

fn length_eligible(matcher: &Matcher, index: &Index, id: u32) -> bool {
    matcher.needle.len() <= index.names.byte_len(id).saturating_add(matcher.budget)
}

#[cfg(test)]
#[path = "searchnamebits_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "searchnamebits_unicode_tests.rs"]
mod unicode_tests;
