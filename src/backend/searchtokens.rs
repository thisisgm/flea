use super::{searchpool, Index, Rows, Scratch};
use crate::backend::searchbits;
use crate::backend::searchmatch::{fold, subsequence_reach, Letter, Matcher};
use crate::backend::searchnames::GROUP_NAMES;
use std::ops::Range;

const AND: i32 = 3_250_000;
// A literal inside a word or in a parent ranks below word starts and above split terms.
const LITERAL: i32 = 3_400_000;
const STEM: i32 = 640;
const STEM_END: i32 = 550;
const PREFIX: i32 = 480;
const BOUNDARY: i32 = 320;
const SUBSTRING: i32 = 160;
const CONTEXT_STEM_BONUS: i32 = 96;
const PRIMARY_LEAF_WEIGHT: i32 = 4;
const COMPLETION_LENGTH_CAP: usize = 128;
const WEAK_LEAF_WEIGHT: i32 = 2;
const DIRECTORY_PENALTY: i32 = 768;
const TOKEN_BITMAP_WORD_LIMIT: usize = 128 * 1024;

#[derive(Clone, Default)]
pub(crate) struct Tokens {
    terms: Vec<Token>,
    bits: u64,
}

impl Tokens {
    pub(crate) fn new(query: &str) -> Self {
        let mut words = query.split_whitespace();
        let (Some(first), Some(second)) = (words.next(), words.next()) else {
            return Self::default();
        };
        let mut bits = 0;
        let terms = std::iter::once(first)
            .chain(std::iter::once(second))
            .chain(words)
            .map(|word| {
                bits |= searchbits::mask(word.as_bytes());
                Token::new(word)
            })
            .collect();
        Self { terms, bits }
    }

    pub(crate) fn active(&self) -> bool {
        !self.terms.is_empty()
    }

    pub(super) fn score(
        &self,
        matcher: &Matcher,
        index: &Index,
        rows: Rows<'_>,
        threads: usize,
    ) -> Vec<(i32, u32)> {
        let groups = index.names.len().div_ceil(GROUP_NAMES);
        // Bound temporary storage for long queries. Later terms keep the scalar gate.
        let bitmap_terms = TOKEN_BITMAP_WORD_LIMIT / groups.max(1);
        let candidates: Vec<Vec<u64>> = self
            .terms
            .iter()
            .take(bitmap_terms)
            .map(|term| {
                let filter = index
                    .names
                    .filter(term.suffix_bits[0] | (self.bits & searchbits::UNKNOWN), 0);
                (0..groups).map(|group| filter.word(group)).collect()
            })
            .collect();
        if threads == 1 {
            return self.score_rows(matcher, index, rows, 0..rows.len(), &candidates);
        }
        let chunk = rows.len().div_ceil(threads);
        let candidates = &candidates;
        let jobs = (0..rows.len()).step_by(chunk).map(|start| {
            let end = (start + chunk).min(rows.len());
            move || self.score_rows(matcher, index, rows, start..end, candidates)
        });
        searchpool::run(jobs).into_iter().flatten().collect()
    }

    fn score_rows(
        &self,
        matcher: &Matcher,
        index: &Index,
        rows: Rows<'_>,
        chunk: Range<usize>,
        candidates: &[Vec<u64>],
    ) -> Vec<(i32, u32)> {
        let mut raw = Scratch::default();
        let mut path = Vec::new();
        let mut reach = vec![0; self.terms.len()];
        let mut parent = None;
        rows.iter(chunk)
            .filter_map(|row| {
                let entry = &index.rows[row as usize];
                let name_bits = index.names.bits(entry.name as usize);
                if !searchbits::possible(self.bits, name_bits | index.blocks.bits(entry.parent), 0)
                {
                    return None;
                }
                if parent != Some(entry.parent) {
                    parent = Some(entry.parent);
                    index.blocks.ancestors(entry.parent, &mut raw.ancestors);
                    for (term, at) in self.terms.iter().zip(&mut reach) {
                        *at = 0;
                        for &name in raw.ancestors.iter().rev() {
                            *at = subsequence_reach(&term.needle, index.names.get(name), *at);
                            *at += usize::from(term.needle.get(*at) == Some(&'/'));
                        }
                    }
                }
                let id = entry.name as usize;
                // A parent can satisfy part or all of a term. Only a term with
                // zero parent reach needs the entire term in the basename.
                if self
                    .terms
                    .iter()
                    .zip(&reach)
                    .enumerate()
                    .any(|(slot, (term, &at))| {
                        if let Some(words) = candidates.get(slot).filter(|_| at == 0) {
                            words[id / GROUP_NAMES] & (1 << (id % GROUP_NAMES)) == 0
                        } else {
                            !searchbits::possible(term.suffix_bits[at], name_bits, 0)
                        }
                    })
                {
                    return None;
                }
                let name = index.names.get(entry.name);
                if self.terms.iter().zip(&reach).any(|(term, &at)| {
                    subsequence_reach(&term.needle, name, at) != term.needle.len()
                }) {
                    return None;
                }
                fold(index.raw_into(row as usize, &mut raw), &mut path);
                let base = path
                    .iter()
                    .rposition(|c| c.lower == '/')
                    .map_or(0, |at| at + 1);
                self.rank(matcher, &path, base, index.is_dir(row as usize))
                    .map(|score| (score, row))
            })
            .collect()
    }

    fn rank(&self, matcher: &Matcher, path: &[Letter], base: usize, dir: bool) -> Option<i32> {
        let (parents, name) = path.split_at(base);
        if let Some(score) = matcher.literal_name(name) {
            return Some(score);
        }
        let literal_name = match_text(name, &matcher.needle);
        if literal_name >= SUBSTRING || match_text(path, &matcher.needle) >= SUBSTRING {
            return Some(LITERAL + literal_name);
        }

        let mut earlier = 0;
        let (last, first) = self.terms.split_last()?;
        for term in first {
            let context = match_text(parents, &term.needle);
            let leaf = match_text(name, &term.needle);
            earlier += context.max(leaf) + i32::from(context == STEM) * CONTEXT_STEM_BONUS;
        }

        let last = &last.needle;
        let leaf = match_text(name, last);
        let primary_parent = parents
            .get(..parents.len().saturating_sub(1))
            .and_then(|parents| parents.rsplit(|c| c.lower == '/').next())
            .map_or(0, |part| match_text(part, last));
        let score = if !dir && leaf < SUBSTRING && primary_parent == STEM {
            PRIMARY_LEAF_WEIGHT * STEM
        } else if leaf >= SUBSTRING {
            // Shorter stem completions beat longer completions inside each match tier.
            PRIMARY_LEAF_WEIGHT * leaf + COMPLETION_LENGTH_CAP.saturating_sub(name.len()) as i32
        } else {
            let context = match_text(parents, last);
            context.max(leaf * WEAK_LEAF_WEIGHT)
        };
        let context = earlier / first.len().max(1) as i32;
        let directory = if dir { DIRECTORY_PENALTY } else { 0 };
        Some(AND + score + context - directory)
    }
}

// Exact path components and stems count above contiguous matches inside a word.
fn match_text(text: &[Letter], query: &[char]) -> i32 {
    let mut strongest = 0;
    for (at, window) in text.windows(query.len()).enumerate() {
        if !window.iter().zip(query).all(|(a, b)| a.lower == *b) {
            continue;
        }
        let starts = at == 0 || text[at - 1].lower == '/';
        let suffix = text.get(at + query.len()).map(|c| c.lower);
        if starts && matches!(suffix, None | Some('.' | '/')) {
            return STEM;
        }
        strongest = strongest.max(if matches!(suffix, None | Some('.' | '/')) {
            STEM_END
        } else if starts {
            PREFIX
        } else if window[0].boundary {
            BOUNDARY
        } else {
            SUBSTRING
        });
    }
    strongest
}

// Cache a presence mask for every token suffix an ancestor can leave to the basename.
#[derive(Clone)]
struct Token {
    needle: Vec<char>,
    suffix_bits: Vec<u64>,
}

impl Token {
    fn new(word: &str) -> Self {
        let needle: Vec<_> = word
            .chars()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
            .collect();
        let mut suffix_bits = vec![0; needle.len() + 1];
        for (at, &letter) in needle.iter().enumerate().rev() {
            let mut bytes = [0; 4];
            suffix_bits[at] =
                suffix_bits[at + 1] | searchbits::mask(letter.encode_utf8(&mut bytes).as_bytes());
        }
        Self {
            needle,
            suffix_bits,
        }
    }
}

#[cfg(test)]
#[path = "searchtokens_bitmap_tests.rs"]
mod bitmap_tests;
