use super::{Index, NameSlot, NO_SCORE, TYPO_LATER};
use crate::backend::searchbits::{self, UNKNOWN};
use crate::backend::searchmatch::ascii::{Bits, Own};
use crate::backend::searchmatch::{Letter, Matcher, State, WORD};
#[cfg(test)]
use crate::backend::searchmatch::{HIT_SPAN, NAME};
use crate::backend::searchnames::GROUP_NAMES;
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
        strict: Option<&Matcher>,
        index: &Index,
        first: usize,
        slots: &mut [NameSlot],
        generation: u32,
    ) -> (usize, usize, usize) {
        self.state.resize(matcher.needle.len());
        let filter_groups = matcher.budget == 0 && matcher.bits & UNKNOWN == 0;
        let (mut scored, mut real, mut touched) = (0, 0, 0);
        for (group, slots) in (first / GROUP_NAMES..).zip(slots.chunks_mut(GROUP_NAMES)) {
            if filter_groups {
                let bits = index.names.group_bits(group);
                // Unknown bytes can fold to ASCII, so they keep the whole group eligible.
                if bits & UNKNOWN == 0 && matcher.bits & !bits != 0 {
                    continue;
                }
            }
            touched += slots.len();
            let first = (group * GROUP_NAMES) as u32;
            for (id, slot) in (first..).zip(slots) {
                *slot = NameSlot {
                    generation,
                    ..NameSlot::default()
                };
                if eligible(matcher, index, id) {
                    (slot.score, slot.own) = self.score_split(matcher, strict, index, id);
                    scored += 1;
                    real += usize::from(slot.score >= WORD);
                }
            }
        }
        (scored, real, touched)
    }

    // The typo scores a strict pass left for later: only the typo arm is left to run on them.
    pub(super) fn fill_slots(
        &mut self,
        matcher: &Matcher,
        index: &Index,
        first: usize,
        slots: &mut [NameSlot],
    ) {
        for (id, slot) in (first as u32..).zip(slots) {
            if slot.score == TYPO_LATER {
                slot.score = self.score_typo(matcher, index, id);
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
    searchbits::possible(matcher.bits, index.names.bits(id as usize), matcher.budget)
        && matcher.needle.len() <= index.names.byte_len(id).saturating_add(matcher.budget)
}
