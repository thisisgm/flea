// Scoring visits candidate name ids and their parents; reusable storage belongs to the session.
use super::*;
use crate::backend::searchbits;
use crate::backend::searchmatch::{
    fold, Letter, Matcher, State, ALIGNED, HIT_SPAN, LOOSE, LOOSE_FALLBACK_PENALTY, NAME,
    PENDING_ALIGNED, PENDING_NAME, PENDING_PATH, SHADOW_TYPO, WORD,
};

#[path = "searchscratch.rs"]
mod scratch;
pub(crate) use scratch::QueryScratch;

#[path = "searchrowplan.rs"]
mod plan;
use plan::RowPlan;

#[cfg(test)]
#[path = "searchpostings_tests.rs"]
mod postings_tests;

#[path = "searchscore_classes.rs"]
mod classes;
#[cfg(test)]
pub(crate) use classes::TYPO_CLASS;
pub(crate) use classes::{boundary, class, class_counts, drop_typos, hide_typos, last_class};

#[path = "searchscore_resolve.rs"]
mod resolve;
#[cfg(test)]
use resolve::held_suffix;
pub(crate) use resolve::{resolve, resolve_head};

#[derive(Clone, Copy)]
pub(crate) enum Rows<'a> {
    All(usize),
    Subset(&'a [u32]),
}

impl<'a> Rows<'a> {
    pub(crate) fn len(self) -> usize {
        match self {
            Self::All(len) => len,
            Self::Subset(rows) => rows.len(),
        }
    }

    pub(super) fn iter(self, chunk: std::ops::Range<usize>) -> impl Iterator<Item = u32> + 'a {
        let (range, subset) = match self {
            Self::All(_) => (chunk, &[][..]),
            Self::Subset(rows) => (0..0, &rows[chunk]),
        };
        // Index::push_name rejects row IDs at or above the u32 sentinel.
        (range.start as u32..range.end as u32).chain(subset.iter().copied())
    }
}

#[cfg(test)]
pub(crate) fn score_all(matcher: &Matcher, rows: &[u32], index: &Index) -> Vec<(i32, u32)> {
    score_cached(
        matcher,
        Rows::Subset(rows),
        index,
        &mut QueryScratch::default(),
    )
}

pub(crate) fn score_cached(
    matcher: &Matcher,
    rows: Rows<'_>,
    index: &Index,
    scratch: &mut QueryScratch,
) -> Vec<(i32, u32)> {
    #[cfg(test)]
    for counter in [&index.names_scored, &index.dirs_scored, &index.paths_scored] {
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    if matcher.tokens.active() {
        let threads = if rows.len() < PARALLEL_ROWS_AT {
            1
        } else {
            scratch.threads(rows.len())
        };
        return matcher.tokens.score(matcher, index, rows, threads);
    }
    scratch.begin(index);
    scratch.names(matcher, None, rows, index);
    let hits = score_rows(matcher, rows, index, scratch);
    scratch.end();
    hits
}

// Pass 1, with typo work only when no basename holds the query exactly, as prefix or at a word start; true when hits hold every typo match.
pub(crate) fn score_shown(
    matcher: &Matcher,
    rows: Rows<'_>,
    index: &Index,
    scratch: &mut QueryScratch,
) -> (Vec<(i32, u32)>, bool) {
    scratch.score_shown_using(matcher, rows, rows, index)
}

impl QueryScratch {
    // Score names from the full candidate pool, then use the strict subset if typos stay hidden.
    pub(crate) fn score_shown_using(
        &mut self,
        matcher: &Matcher,
        rows: Rows<'_>,
        strict_rows: Rows<'_>,
        index: &Index,
    ) -> (Vec<(i32, u32)>, bool) {
        if matcher.budget == 0 {
            return (score_cached(matcher, rows, index, self), true);
        }
        #[cfg(test)]
        for counter in [&index.names_scored, &index.dirs_scored, &index.paths_scored] {
            counter.store(0, std::sync::atomic::Ordering::Relaxed);
        }
        self.begin(index);
        let strict = matcher.strict();
        let real = self.names(matcher, Some(&strict), rows, index);
        // A name table can hold names no row uses any more, so the rows confirm a real match.
        if real > 0 {
            let hits = score_rows(&strict, strict_rows, index, self);
            if hits.iter().any(|hit| class(hit.0) <= class(WORD)) {
                self.end();
                return (hits, false);
            }
        }
        self.fill_typos(matcher, index);
        let hits = score_rows(matcher, rows, index, self);
        self.end();
        (hits, true)
    }
}

// The row half of pass 1: each row's name score, lifted by its parents where a path check can.
fn score_rows(
    matcher: &Matcher,
    rows: Rows<'_>,
    index: &Index,
    scratch: &mut QueryScratch,
) -> Vec<(i32, u32)> {
    let mut first = [0; 4];
    let aligned = matcher.prefix != 0;
    let mut gates = RowGates {
        parents: &[],
        needle_len: matcher.needle.len(),
        path_edits: if aligned { matcher.budget } else { 0 },
        first_bits: matcher.needle.first().map_or(0, |c| {
            searchbits::mask(c.encode_utf8(&mut first).as_bytes())
        }),
        pending: if aligned {
            PENDING_ALIGNED
        } else {
            PENDING_PATH
        },
        tier: if aligned { ALIGNED } else { NAME },
    };
    let mut plan = std::mem::take(&mut scratch.row_plan);
    let rows = if plan.prepare(matcher, rows, index, scratch, &gates) {
        Rows::Subset(&plan.candidates)
    } else {
        rows
    };
    gates.parents = &plan.parents;
    #[cfg(test)]
    {
        scratch.counters.row_candidates = rows.len();
    }
    let threads = if rows.len() < PARALLEL_ROWS_AT {
        1
    } else {
        scratch.threads(rows.len())
    };
    let hits = if threads == 1 {
        let mut hits = Vec::new();
        let mut temps = std::mem::take(&mut scratch.temps);
        for row in rows.iter(0..rows.len()) {
            let name = scratch.name(index.rows[row as usize].name);
            if let Some(score) =
                score_row(matcher, index, &mut *scratch, &mut temps, row, name, &gates)
            {
                hits.push((score, row));
            }
        }
        temps.flush(index);
        scratch.temps = temps;
        hits
    } else {
        scratch.rows_parallel(index, rows, threads, |cache, temps, row, name| {
            score_row(matcher, index, cache, temps, row, name, &gates)
        })
    };
    scratch.row_plan = plan;
    hits
}

// Rows past this many split into contiguous runs, one per core, each with its own cache of the parent it is on.
pub(crate) const PARALLEL_ROWS_AT: usize = 32_768;

// What a row's path checks read from its parent directory, each computed at most once per directory and query.
trait Parents {
    fn parent_reach(&mut self, matcher: &Matcher, index: &Index, dir: u32) -> usize;
    fn parent_typo(&mut self, matcher: &Matcher, index: &Index, dir: u32) -> bool;
    fn parent_state(&mut self, matcher: &Matcher, index: &Index, dir: u32) -> &State;
    fn parent_letters(&mut self, index: &Index, dir: u32) -> &[Letter];
}

// One row's buffers, reused from row to row.
#[derive(Default)]
struct RowTemps {
    letters: Vec<Letter>,
    path_letters: Vec<Letter>,
    edits: crate::backend::searchtypo::Scratch,
    row_state: Option<State>,
    // Test counts gather per thread and reach the index once per run, so threads never contend on one counter.
    #[cfg(test)]
    tally: [usize; 3],
}

#[cfg(test)]
const PATHS_SCORED: usize = 0;
#[cfg(test)]
const PATH_DP: usize = 1;
#[cfg(test)]
const NAME_DP: usize = 2;

impl RowTemps {
    fn flush(&mut self, _index: &Index) {
        #[cfg(test)]
        for (counter, count) in [&_index.paths_scored, &_index.path_dp, &_index.name_dp]
            .into_iter()
            .zip(std::mem::take(&mut self.tally))
        {
            counter.fetch_add(count, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

struct RowGates<'a> {
    parents: &'a [bool],
    needle_len: usize,
    path_edits: usize,
    first_bits: u64,
    pending: i32,
    tier: i32,
}

impl RowGates<'_> {
    fn parent_possible(&self, matcher: &Matcher, bits: u64) -> bool {
        searchbits::possible(self.first_bits, bits, self.path_edits)
            && searchbits::possible(matcher.parent_bits, bits, self.path_edits)
    }
}

// One row's pass-1 score from its name's score and its parent's checks; None when the row does not match.
fn score_row<P: Parents>(
    matcher: &Matcher,
    index: &Index,
    parents: &mut P,
    temps: &mut RowTemps,
    row: u32,
    name: Option<i32>,
    gates: &RowGates<'_>,
) -> Option<i32> {
    let entry = index.rows[row as usize];
    let entry_parent = entry.parent();
    let mut score = name;
    // A basename subsequence still takes the whole-path DP, which holds every basename alignment, so its parents can lift it.
    if gates.needle_len == 0
        || score.is_some_and(|score| score > NAME + HIT_SPAN || score == PENDING_NAME)
        || entry_parent == EMPTY
    {
        return score;
    }
    if !gates
        .parents
        .get(entry_parent as usize)
        .copied()
        .unwrap_or_else(|| gates.parent_possible(matcher, index.blocks.bits(entry_parent)))
    {
        return score;
    }
    let path_edits = gates.path_edits;
    let bits = index.blocks.bits(entry_parent);
    let name_bits = index.names.bits(entry.name as usize);
    let path_limit = index.blocks.text_len(entry_parent) as usize
        + 1
        + index.names.byte_len(entry.name)
        + path_edits;
    if gates.needle_len > path_limit
        || !searchbits::possible(matcher.bits, bits | name_bits, path_edits)
    {
        return score;
    }
    let reach = parents.parent_reach(matcher, index, entry_parent);
    if path_edits == 0
        && (!searchbits::possible(matcher.suffix_bits[reach], name_bits, 0)
            || matcher.reach(index.names.get(entry.name), reach) != gates.needle_len)
    {
        return score;
    }
    let exact_prefix = reach >= matcher.prefix;
    let typo_prefix =
        !exact_prefix && path_edits > 0 && parents.parent_typo(matcher, index, entry_parent);
    if !exact_prefix && !typo_prefix {
        return score;
    }
    if exact_prefix
        && (path_edits == 0
            || matcher.reach(index.names.get(entry.name), reach) == gates.needle_len)
    {
        // An extension-qualified query that only matches across the path is weaker than a basename typo.
        if matcher.extension_query() && score.is_none_or(|score| score < NAME - HIT_SPAN) {
            let typo = score.filter(|&score| score > SHADOW_TYPO);
            return Some(typo.map_or(LOOSE, |score| score - LOOSE_FALLBACK_PENALTY));
        }
        // The path DP hit outranks both typo arms.
        if matcher.defer {
            #[cfg(test)]
            {
                temps.tally[PATHS_SCORED] += 1;
            }
            return Some(gates.pending);
        }
        let parent = parents.parent_state(matcher, index, entry_parent);
        let state = temps
            .row_state
            .get_or_insert_with(|| State::new(matcher.needle.len()));
        state.copy_from(parent);
        matcher.advance(state, index.names.get(entry.name), &mut temps.letters, true);
        #[cfg(test)]
        {
            temps.tally[PATH_DP] += 1;
        }
        score = score.max(state.score(gates.tier));
    }
    if path_edits > 0 && !score.is_some_and(|score| score >= ALIGNED - HIT_SPAN) {
        temps.path_letters.clear();
        temps
            .path_letters
            .extend_from_slice(parents.parent_letters(index, entry_parent));
        fold(index.names.get(entry.name), &mut temps.letters);
        temps.path_letters.extend_from_slice(&temps.letters);
        score = score.max(matcher.distance(&temps.path_letters, &mut temps.edits).map(
            |distance| {
                crate::backend::searchmatch::TYPO
                    - distance as i32 * crate::backend::searchmatch::TYPO_EDIT
            },
        ));
    }
    #[cfg(test)]
    {
        temps.tally[PATHS_SCORED] += 1;
    }
    score
}
