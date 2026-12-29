use super::{searchpool, Index, Row, Rows, Scratch};
use crate::backend::searchbits;
use crate::backend::searchmatch::{
    ascii::{matched_starts, Ascii, Text},
    fold, subsequence_reach, Letter, Matcher,
};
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
                let token = Token::new(word);
                bits |= token.suffix_bits[0];
                token
            })
            .collect();
        Self { terms, bits }
    }

    pub(crate) fn active(&self) -> bool {
        !self.terms.is_empty()
    }

    pub(crate) fn matches_path(&self, path: &[u8]) -> bool {
        self.terms
            .iter()
            .all(|term| subsequence_reach(&term.needle, path, 0) == term.needle.len())
    }

    pub(super) fn score(
        &self,
        matcher: &Matcher,
        index: &Index,
        rows: Rows<'_>,
        threads: usize,
    ) -> Vec<(i32, u32)> {
        if threads == 1 {
            return self.score_rows(matcher, index, rows, 0..rows.len());
        }
        let chunk = rows.len().div_ceil(threads);
        let jobs = (0..rows.len()).step_by(chunk).map(|start| {
            let end = (start + chunk).min(rows.len());
            move || self.score_rows(matcher, index, rows, start..end)
        });
        searchpool::run(jobs).into_iter().flatten().collect()
    }

    fn score_rows(
        &self,
        matcher: &Matcher,
        index: &Index,
        rows: Rows<'_>,
        chunk: Range<usize>,
    ) -> Vec<(i32, u32)> {
        let mut raw = Scratch::default();
        let mut path = Vec::new();
        let mut reach = vec![0; self.terms.len()];
        let mut parent = None;
        let score = |(row, entry): (u32, &Row)| {
            let entry_parent = entry.parent();
            let name_bits = index.names.bits(entry.name as usize);
            if !searchbits::possible(self.bits, name_bits | index.blocks.bits(entry_parent), 0) {
                return None;
            }
            if parent != Some(entry_parent) {
                parent = Some(entry_parent);
                index.blocks.ancestors(entry_parent, &mut raw.ancestors);
                for (term, at) in self.terms.iter().zip(&mut reach) {
                    *at = 0;
                    for &name in raw.ancestors.iter().rev() {
                        *at = subsequence_reach(&term.needle, index.names.get(name), *at);
                        *at += usize::from(term.needle.get(*at) == Some(&'/'));
                    }
                }
            }
            let name = index.names.get(entry.name);
            if self.terms.iter().zip(&reach).any(|(term, &at)| {
                !searchbits::possible(term.suffix_bits[at], name_bits, 0)
                    || subsequence_reach(&term.needle, name, at) != term.needle.len()
            }) {
                return None;
            }
            let bytes = index.raw_into(row as usize, &mut raw);
            let dir = index.is_dir(row as usize);
            let rank = if let Some(query) = matcher.ascii_needle().filter(|_| bytes.is_ascii()) {
                self.rank_ascii(matcher, bytes, query, dir)
            } else {
                fold(bytes, &mut path);
                let base = path.iter().rposition(|c| c.lower == '/').map_or(0, |at| at + 1);
                self.rank(matcher, &path, base, dir)
            };
            rank.map(|score| (score, row))
        };
        match rows {
            Rows::All(_) => {
                let ids = chunk.start as u32..chunk.end as u32;
                ids.zip(&index.rows[chunk]).filter_map(score).collect()
            }
            Rows::Subset(subset) => subset[chunk]
                .iter()
                .map(|&row| (row, &index.rows[row as usize]))
                .filter_map(score)
                .collect(),
        }
    }

    fn rank(&self, matcher: &Matcher, path: &[Letter], base: usize, dir: bool) -> Option<i32> {
        let name = &path[base..];
        if let Some(score) = matcher.literal_name(name) {
            return Some(score);
        }
        let literal_name = match_text(name, &matcher.needle);
        if literal_name >= SUBSTRING || match_text(path, &matcher.needle) >= SUBSTRING {
            return Some(LITERAL + literal_name);
        }
        let parent = path[..base.saturating_sub(1)]
            .iter().rposition(|c| c.lower == '/').map_or(0, |at| at + 1);
        self.rank_terms(base, parent, path.len(), dir, |range, term| {
            match_text(&path[range], &term.needle)
        })
    }

    fn rank_ascii(&self, matcher: &Matcher, path: &[u8], query: &[u8], dir: bool) -> Option<i32> {
        let base = memchr::memrchr(b'/', path).map_or(0, |at| at + 1);
        if let Some(score) = matcher.literal_name_ascii(&path[base..], query) {
            return Some(score);
        }
        let literal_name = match_ascii(path, base..path.len(), query);
        if literal_name >= SUBSTRING || match_ascii(path, 0..path.len(), query) >= SUBSTRING {
            return Some(LITERAL + literal_name);
        }
        let parent = memchr::memrchr(b'/', &path[..base.saturating_sub(1)]).map_or(0, |at| at + 1);
        self.rank_terms(base, parent, path.len(), dir, |range, term| {
            match_ascii(path, range, &term.ascii)
        })
    }

    fn rank_terms(
        &self,
        base: usize,
        parent: usize,
        end: usize,
        dir: bool,
        score_text: impl Fn(Range<usize>, &Token) -> i32,
    ) -> Option<i32> {
        let mut earlier = 0;
        let (last, first) = self.terms.split_last()?;
        for term in first {
            let context = score_text(0..base, term);
            let leaf = score_text(base..end, term);
            earlier += context.max(leaf) + i32::from(context == STEM) * CONTEXT_STEM_BONUS;
        }

        let leaf = score_text(base..end, last);
        let primary_parent = score_text(parent..base.saturating_sub(1), last);
        let score = if !dir && leaf < SUBSTRING && primary_parent == STEM {
            PRIMARY_LEAF_WEIGHT * STEM
        } else if leaf >= SUBSTRING {
            // Shorter stem completions beat longer completions inside each match tier.
            PRIMARY_LEAF_WEIGHT * leaf + COMPLETION_LENGTH_CAP.saturating_sub(end - base) as i32
        } else {
            let context = score_text(0..base, last);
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
        let tier = match_tier(starts, matches!(suffix, None | Some('.' | '/')), window[0].boundary);
        if tier == STEM {
            return STEM;
        }
        strongest = strongest.max(tier);
    }
    strongest
}

fn match_ascii(path: &[u8], range: Range<usize>, query: &[u8]) -> i32 {
    let text = &path[range.clone()];
    let mut strongest = 0;
    for at in matched_starts(text, query) {
        let starts = at == 0 || text[at - 1] == b'/';
        let ends = matches!(text.get(at + query.len()), None | Some(b'.' | b'/'));
        let tier = match_tier(starts, ends, Ascii(path).boundary(range.start + at));
        if tier == STEM {
            return STEM;
        }
        strongest = strongest.max(tier);
    }
    strongest
}

fn match_tier(starts: bool, ends: bool, boundary: bool) -> i32 {
    match (starts, ends, boundary) {
        (true, true, _) => STEM,
        (_, true, _) => STEM_END,
        (true, false, _) => PREFIX,
        (_, _, true) => BOUNDARY,
        _ => SUBSTRING,
    }
}

// Cache a presence mask for every token suffix an ancestor can leave to the basename.
#[derive(Clone)]
struct Token {
    needle: Vec<char>,
    ascii: Vec<u8>,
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
            suffix_bits[at] = suffix_bits[at + 1] | searchbits::char_mask(letter);
        }
        let ascii = needle.iter().map(|&c| c as u8).collect();
        Self { needle, ascii, suffix_bits }
    }
}

#[cfg(test)]
#[path = "searchtokens_bitmap_tests.rs"]
mod bitmap_tests;
