// Typed search has its own matcher; folder jump keeps the legacy fuzzy scorer.
use super::searchbits;
use super::searchindex::tokens::Tokens;

#[path = "searchmatch_state.rs"]
mod state;
pub(crate) use state::{
    fold, separator, subsequence_reach, Letter, State, BASENAME_BONUS, BOUNDARY_BONUS, RUN_BONUS,
};

pub(crate) const EXACT: i32 = 5_000_000;
pub(crate) const PREFIX: i32 = 4_000_000;
pub(crate) const WORD: i32 = 3_500_000;
pub(crate) const ALIGNED: i32 = 3_000_000;
pub(crate) const NAME: i32 = 2_000_000;
pub(crate) const TYPO: i32 = 1_000_000;
pub(crate) const LOOSE: i32 = 500_000;
// Each typo edit takes this much off a typo score.
pub(crate) const TYPO_EDIT: i32 = 1000;
pub(crate) const MAX_EDITS: usize = 2;
const TWO_EDITS_MIN_LEN: usize = 8;
const ONE_EDIT_MIN_LEN: usize = 4;
const ONE_EDIT: usize = 1;
// One point records a loose path match without crossing an edit-distance step.
pub(crate) const LOOSE_FALLBACK_PENALTY: i32 = 1;
// The best score a shadow typo can take: an answer drops it, narrowing keeps it.
pub(crate) const SHADOW_TYPO: i32 = TYPO - super::searchtypo::SHADOW as i32 * TYPO_EDIT;
// A DP hit moves a score at most this far inside its tier.
pub(crate) const HIT_SPAN: i32 = 100_000;
// Pass-1 markers for rows whose class is known and whose score inside it waits for the DP; a real score is never negative.
pub(crate) const PENDING_ALIGNED: i32 = -3;
pub(crate) const PENDING_NAME: i32 = -2;
// A NAME-class row whose basename alone is not a subsequence, so a parent-state bound can rank it before its DP.
pub(crate) const PENDING_PATH: i32 = -1;
#[cfg(test)]
thread_local! {
    static PARENT_SCORE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(test)]
pub(crate) fn parent_score(enabled: bool) {
    PARENT_SCORE.with(|flag| flag.set(enabled));
}

fn edit_budget(query: &str) -> usize {
    let count = query.chars().filter(|c| c.is_alphanumeric()).count();
    if query.chars().next().is_some_and(|c| !c.is_alphanumeric()) {
        0
    } else if count >= TWO_EDITS_MIN_LEN {
        MAX_EDITS
    } else if count >= ONE_EDIT_MIN_LEN {
        ONE_EDIT
    } else {
        0
    }
}

#[derive(Clone)]
pub(crate) struct Matcher {
    pub needle: Vec<char>,
    ascii: Option<Vec<u8>>,
    pub bits: u64,
    pub parent_bits: u64,
    pub suffix_bits: Vec<u64>,
    pub budget: usize,
    span: Option<usize>,
    abbreviation: Option<usize>,
    pub tokens: Tokens,
    typo: super::searchtypo::Plan,
    pub prefix: usize,
    parent_typo: super::searchtypo::Plan,
    // Pass 1 of a ranked answer: a name or path that matches as a subsequence gets its class marker instead of its DP.
    pub defer: bool,
    // A test-only same-process control for the completed-parent shortcut; production always enables it.
    #[cfg(test)]
    pub parent_score: bool,
    // For each byte, the query positions (bit k for needle[k - 1]) its lowercase letter matches; None past 63 positions.
    lanes: Option<Box<[u64; 256]>>,
}

impl Matcher {
    pub(crate) fn new(query: &str) -> Self {
        let tokens = Tokens::new(query);
        let trimmed = query.trim();
        let query = if tokens.active() || trimmed.is_empty() {
            query
        } else {
            trimmed
        };
        let needle: Vec<char> = query
            .chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect();
        let budget = if tokens.active() {
            0
        } else {
            edit_budget(query)
        };
        let span = ranking::span_limit(&needle, budget);
        let abbreviation = ranking::abbreviation_split(query);
        let typo = super::searchtypo::Plan::new(&needle);
        let prefix = needle
            .iter()
            .rposition(|&c| c == '/')
            .map_or(0, |at| at + 1);
        let parent_typo = super::searchtypo::Plan::new(&needle[..prefix]);
        let ascii = needle
            .iter()
            .all(char::is_ascii)
            .then(|| needle.iter().map(|&c| c as u8).collect());
        let parent: String = needle[..prefix].iter().collect();
        let mut suffix_bits = vec![0; needle.len() + 1];
        let mut encoded = [0; 4];
        for at in (0..needle.len()).rev() {
            suffix_bits[at] = suffix_bits[at + 1]
                | searchbits::mask(needle[at].encode_utf8(&mut encoded).as_bytes());
        }
        let lanes = (needle.len() < u64::BITS as usize).then(|| {
            let mut lanes = Box::new([0u64; 256]);
            for byte in 0..=u8::MAX {
                for (at, &c) in needle.iter().enumerate() {
                    if byte.is_ascii() && byte.to_ascii_lowercase() as char == c {
                        lanes[byte as usize] |= 1 << (at + 1);
                    }
                }
            }
            lanes
        });
        Self {
            needle,
            ascii,
            bits: searchbits::mask(query.as_bytes()),
            parent_bits: searchbits::mask(parent.as_bytes()),
            suffix_bits,
            budget,
            span,
            abbreviation,
            tokens,
            typo,
            prefix,
            parent_typo,
            defer: false,
            lanes,
            #[cfg(test)]
            parent_score: PARENT_SCORE.with(std::cell::Cell::get),
        }
    }

    // The DP over one name or directory part, as fold then State::advance would run it.
    pub(crate) fn advance(
        &self,
        state: &mut State,
        bytes: &[u8],
        letters: &mut Vec<Letter>,
        basename: bool,
    ) {
        match self.lanes.as_deref().filter(|_| bytes.is_ascii()) {
            Some(lanes) => {
                state.advance_lanes(lanes, self.needle.len(), bytes, basename);
                if basename {
                    if let Some(score) = self.acronym_score(ascii::Ascii(bytes)) {
                        state.hit = state.hit.max(score);
                    }
                }
            }
            None => {
                fold(bytes, letters);
                state.advance(&self.needle, letters, basename);
                if basename {
                    if let Some(score) = self.acronym_score(letters.as_slice()) {
                        state.hit = state.hit.max(score);
                    }
                }
            }
        }
    }

    pub(crate) fn deferred(query: &str) -> Self {
        Self {
            defer: true,
            ..Self::new(query)
        }
    }

    // The same query with no edit budget: every exact, prefix, word, name and path score, and no typo arm or typo filter.
    pub(crate) fn strict(&self) -> Self {
        Self {
            budget: 0,
            ..self.clone()
        }
    }

    pub(crate) fn can_narrow(before: &str, now: &str) -> bool {
        if !now.starts_with(before) || now.chars().any(char::is_whitespace) {
            return false;
        }
        let budget = edit_budget(before);
        // The first slash enables path typos, so it must not enlarge the match set.
        budget == edit_budget(now) && (budget == 0 || before.contains('/') || !now.contains('/'))
    }

    // A filename that starts with the literal query, or holds it at a word start.
    pub(crate) fn literal_name(&self, letters: &[Letter]) -> Option<i32> {
        let prefix = |at: usize| {
            letters.get(at..at + self.needle.len()).is_some_and(|part| {
                part.iter()
                    .zip(&self.needle)
                    .all(|(letter, query)| letter.lower == *query)
            })
        };
        if prefix(0) {
            return Some(self.prefix_score(letters));
        }
        (1..letters.len())
            .any(|at| letters[at].boundary && prefix(at))
            .then(|| self.compact(WORD, letters.len()))
    }

    pub(crate) fn name(
        &self,
        letters: &[Letter],
        state: &mut State,
        edits: &mut super::searchtypo::Scratch,
    ) -> Option<i32> {
        if self.needle.is_empty() {
            return Some(0);
        }
        if let Some(score) = self.literal_name(letters) {
            return Some(score);
        }
        let mut at = 0;
        for letter in letters {
            if self.needle.get(at) == Some(&letter.lower) {
                at += 1;
            }
        }
        if at == self.needle.len() {
            if let Some(score) = self.loose_score(letters) {
                return Some(score);
            }
            if self.defer {
                return Some(PENDING_NAME);
            }
            state.reset();
            state.advance(&self.needle, letters, true);
            if let Some(score) = self.acronym_score(letters) {
                state.hit = state.hit.max(score);
            }
            return state.score(NAME);
        }
        self.distance(letters, edits)
            .map(|distance| TYPO - distance as i32 * TYPO_EDIT)
    }

    // name_bytes' typo arm alone, for a name in which a strict matcher found no exact, prefix, word or subsequence match.
    pub(crate) fn typo_bytes(
        &self,
        bytes: &[u8],
        letters: &mut Vec<Letter>,
        edits: &mut super::searchtypo::Scratch,
    ) -> Option<i32> {
        let packed = self
            .ascii
            .as_ref()
            .filter(|_| bytes.is_ascii())
            .and_then(|_| self.typo.ascii_distance(ascii::Ascii(bytes), self.budget));
        let distance = match packed {
            Some(distance) => distance,
            None => {
                fold(bytes, letters);
                self.distance(letters, edits)
            }
        };
        distance.map(|distance| TYPO - distance as i32 * TYPO_EDIT)
    }

    pub(crate) fn name_bytes(
        &self,
        bytes: &[u8],
        letters: &mut Vec<Letter>,
        state: &mut State,
        edits: &mut super::searchtypo::Scratch,
    ) -> Option<i32> {
        if let Some(query) = self.ascii.as_ref().filter(|_| bytes.is_ascii()) {
            return ascii::name(self, query, bytes, letters, state, edits);
        }
        fold(bytes, letters);
        self.name(letters, state, edits)
    }

    // name_bytes, plus with defer the basename score a PENDING_NAME name holds when one read of an ASCII name gives it.
    pub(crate) fn name_own(
        &self,
        bytes: &[u8],
        letters: &mut Vec<Letter>,
        state: &mut State,
        edits: &mut super::searchtypo::Scratch,
        bits: &mut ascii::Bits,
    ) -> (Option<i32>, Option<ascii::Own>) {
        if let (Some(_), Some(lanes)) = (self.ascii.as_ref(), self.lanes.as_deref()) {
            if let Some(scored) = bytes
                .is_ascii()
                .then(|| ascii::name_own(self, lanes, bytes, letters, edits, bits))
                .flatten()
            {
                return scored;
            }
        }
        (self.name_bytes(bytes, letters, state, edits), None)
    }

    pub(crate) fn reach(&self, bytes: &[u8], at: usize) -> usize {
        subsequence_reach(&self.needle, bytes, at)
    }

    pub(crate) fn distance(
        &self,
        letters: &[Letter],
        scratch: &mut super::searchtypo::Scratch,
    ) -> Option<usize> {
        self.typo
            .distance(&self.needle, letters, self.budget, scratch)
    }

    pub(crate) fn parent_possible(
        &self,
        letters: &[Letter],
        scratch: &mut super::searchtypo::Scratch,
    ) -> bool {
        self.parent_typo
            .distance(&self.needle[..self.prefix], letters, self.budget, scratch)
            .is_some()
    }

    #[cfg(test)]
    pub(crate) fn full(&self, path: &[u8]) -> Option<i32> {
        let mut letters = Vec::new();
        fold(path, &mut letters);
        let base = path.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
        let mut leaf = Vec::new();
        fold(&path[base..], &mut leaf);
        let mut state = State::new(self.needle.len());
        let name = self.name_bytes(
            &path[base..],
            &mut leaf,
            &mut state,
            &mut super::searchtypo::Scratch::default(),
        );
        if name.is_some_and(|score| score > NAME + HIT_SPAN) || base == 0 {
            return name;
        }
        state = State::new(self.needle.len());
        let split = letters.len() - leaf.len();
        state.advance(&self.needle, &letters[..split], false);
        state.advance(&self.needle, &leaf, true);
        if let Some(score) = self.acronym_score(leaf.as_slice()) {
            state.hit = state.hit.max(score);
        }
        let mut path_score = state.score(if self.needle.contains(&'/') {
            ALIGNED
        } else {
            NAME
        });
        if self.extension_query() && name.is_none_or(|score| score < NAME - HIT_SPAN) {
            path_score = path_score.map(|_| LOOSE);
        }
        let mut score = if path_score == Some(LOOSE) {
            let typo = name.filter(|&score| score > SHADOW_TYPO);
            Some(typo.map_or(LOOSE, |score| score - LOOSE_FALLBACK_PENALTY))
        } else {
            name.max(path_score)
        };
        if self.needle.contains(&'/') {
            score = score.max(
                self.distance(&letters, &mut super::searchtypo::Scratch::default())
                    .map(|distance| TYPO - distance as i32 * TYPO_EDIT),
            );
        }
        score
    }
}

#[path = "searchmatch_ranking.rs"]
mod ranking;

#[path = "searchascii.rs"]
pub(crate) mod ascii;

#[cfg(test)]
#[path = "searchmatch_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "searchmatch_ranking_tests.rs"]
mod ranking_tests;

#[cfg(test)]
#[path = "searchmatch_proptest.rs"]
mod proptests;
