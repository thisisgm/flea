use super::{scratch, Index, Parents, QueryScratch, RowTemps, EMPTY, PARALLEL_ROWS_AT};
#[cfg(test)]
use super::{NAME_DP, PATH_DP};
use crate::backend::searchbits;
use crate::backend::searchmatch::{
    fold, Letter, Matcher, State, ALIGNED, BASENAME_BONUS, BOUNDARY_BONUS, HIT_SPAN, NAME,
    PENDING_ALIGNED, PENDING_NAME, PENDING_PATH, RUN_BONUS,
};

// The head resolved, minus every row scored or bounded under the window's floor; path-only rows bounded under it skip their DP.
pub(crate) fn resolve_head(
    matcher: &Matcher,
    index: &Index,
    scratch: &mut QueryScratch,
    head: &mut Vec<(i32, u32)>,
    window: usize,
) -> Vec<(i32, u32)> {
    // The head keeps its own buffer and order; only the path rows move out, into one exact allocation.
    let mut kept = std::mem::take(head);
    let mut paths = Vec::with_capacity(kept.iter().filter(|hit| hit.0 == PENDING_PATH).count());
    kept.retain(|hit| {
        if hit.0 == PENDING_PATH {
            paths.push(*hit);
            false
        } else {
            true
        }
    });
    resolve(matcher, index, scratch, &mut kept);
    let floor = if paths.is_empty() {
        None
    } else {
        window_floor(&kept, window)
    };
    let (mut admitted, mut low) = match floor {
        None => (paths, Vec::new()),
        Some(floor) if paths.len() < PARALLEL_ROWS_AT => {
            let mut letters = std::mem::take(&mut scratch.letters);
            let split = paths.into_iter().partition(|hit| {
                path_bound(matcher, index, &mut *scratch, &mut letters, hit.1, floor) >= floor
            });
            scratch.letters = letters;
            split
        }
        Some(floor) => {
            let threads = scratch.threads(paths.len());
            scratch.partition_parallel(paths, threads, |cache, temps, row| {
                path_bound(matcher, index, cache, &mut temps.letters, row, floor) >= floor
            })
        }
    };
    resolve(matcher, index, scratch, &mut admitted);
    kept.append(&mut admitted);
    if let Some(floor) = window_floor(&kept, window) {
        low.reserve(kept.iter().filter(|hit| hit.0 < floor).count());
        kept.retain(|hit| {
            if hit.0 >= floor {
                true
            } else {
                low.push(*hit);
                false
            }
        });
    }
    *head = kept;
    low
}

// The window-th best raw score: a row under it never reaches the window, because a prior adds under one raw point.
fn window_floor(hits: &[(i32, u32)], window: usize) -> Option<i32> {
    if window == 0 || hits.len() < window {
        return None;
    }
    let mut raws: Vec<i32> = hits.iter().map(|hit| hit.0).collect();
    Some(*raws.select_nth_unstable_by(window - 1, |a, b| b.cmp(a)).1)
}

// The most a path-only row can score: no run crosses its parent's closing `/`, so the first basename letter adds a word start and each later one a run word start.
fn bound(parent: &State, len: usize, from: usize) -> i32 {
    let first = BOUNDARY_BONUS + BASENAME_BONUS;
    let later = RUN_BONUS + first;
    let hit = (from..len)
        .map(|at| parent.best()[at] + first + later * (len - 1 - at) as i32)
        .fold(parent.hit, i32::max);
    NAME + hit.clamp(-HIT_SPAN, HIT_SPAN)
}

// bound for a basename holding the whole needle: each split's parent column plus its lift, capped by bound's run of word starts.
fn lift_bound(parent: &State, len: usize, lift: i32) -> i32 {
    let first = BOUNDARY_BONUS + BASENAME_BONUS;
    let later = RUN_BONUS + first;
    let hit = (1..len)
        .map(|at| parent.best()[at] + lift.min(first + later * (len - 1 - at) as i32))
        .fold(parent.hit, i32::max);
    NAME + hit.clamp(-HIT_SPAN, HIT_SPAN)
}

// The name bits give a first j for free; only a row they cannot rule out pays a fold for the exact one.
fn path_bound<P: Parents>(
    matcher: &Matcher,
    index: &Index,
    parents: &mut P,
    letters: &mut Vec<Letter>,
    row: u32,
    floor: i32,
) -> i32 {
    let entry = index.rows[row as usize];
    let state = parents.parent_state(matcher, index, entry.parent());
    let len = matcher.needle.len();
    let bits = index.names.bits(entry.name as usize);
    let possible = (0..len)
        .find(|&at| searchbits::possible(matcher.suffix_bits[at], bits, 0))
        .unwrap_or(len);
    let rough = bound(state, len, possible);
    if rough < floor {
        return rough;
    }
    bound(
        state,
        len,
        held_suffix(matcher, index.names.get(entry.name), letters),
    )
}

// Where the longest needle suffix a basename holds starts, matched backwards; only a non-ASCII name is folded first.
pub(super) fn held_suffix(matcher: &Matcher, name: &[u8], letters: &mut Vec<Letter>) -> usize {
    let mut from = matcher.needle.len();
    if name.is_ascii() {
        for &byte in name.iter().rev() {
            if from > 0 && byte.to_ascii_lowercase() as char == matcher.needle[from - 1] {
                from -= 1;
            }
        }
        return from;
    }
    fold(name, letters);
    for letter in letters.iter().rev() {
        if from > 0 && letter.lower == matcher.needle[from - 1] {
            from -= 1;
        }
    }
    from
}

// Exact scores for marked rows by score_cached's DP; on a subsequence match best[] only decays by one a letter, so it always hits.
pub(crate) fn resolve(
    matcher: &Matcher,
    index: &Index,
    scratch: &mut QueryScratch,
    hits: &mut [(i32, u32)],
) {
    let pending = hits.iter().filter(|hit| hit.0 < 0).count();
    // Each thread builds the parent states it reads, so the rows split across the name scorer's threads.
    let threads = scratch.threads(pending);
    let owned = scratch.lend_names();
    if threads == 1 {
        let mut temps = std::mem::take(&mut scratch.temps);
        for hit in hits.iter_mut().filter(|hit| hit.0 < 0) {
            resolve_row(matcher, index, &mut *scratch, &mut temps, &owned, hit);
        }
        temps.flush(index);
        scratch.temps = temps;
    } else {
        let owned = &owned;
        scratch.resolve_parallel(index, hits, threads, pending, |cache, temps, hit| {
            resolve_row(matcher, index, cache, temps, owned, hit)
        });
    }
    scratch.return_names(owned);
    scratch.end();
}

// One pending row's exact score: its parent's column carried through its basename.
fn resolve_row<P: Parents>(
    matcher: &Matcher,
    index: &Index,
    parents: &mut P,
    temps: &mut RowTemps,
    owned: &scratch::Owned,
    hit: &mut (i32, u32),
) {
    let entry = index.rows[hit.1 as usize];
    let entry_parent = entry.parent();
    let tier = if hit.0 == PENDING_ALIGNED {
        ALIGNED
    } else {
        NAME
    };
    // Only a row at the scope's top scores on its basename alone; every other match takes the whole-path DP.
    let path = entry_parent != EMPTY;
    // A basename contains no slash, so a query ending in one can only have finished in its parent.
    #[cfg(test)]
    let parent_score = matcher.parent_score;
    #[cfg(not(test))]
    let parent_score = true;
    if parent_score && path && matcher.needle.last() == Some(&'/') {
        if let Some(score) = parents
            .parent_state(matcher, index, entry_parent)
            .score(tier)
        {
            hit.0 = score;
            return;
        }
    }
    // The path DP's basename-only alignments score the name's own score, and bound caps every one that takes a parent letter.
    if let Some(own) = owned.get(entry.name).filter(|_| hit.0 == PENDING_NAME) {
        if !path
            || lift_bound(
                parents.parent_state(matcher, index, entry_parent),
                matcher.needle.len(),
                own.lift(),
            ) <= own.score()
        {
            hit.0 = own.score();
            // The row takes its name's DP score, read once by the name pass.
            #[cfg(test)]
            {
                temps.tally[NAME_DP] += 1;
            }
            return;
        }
    }
    let state = temps
        .row_state
        .get_or_insert_with(|| State::new(matcher.needle.len()));
    // resize also resets every cell, which a fresh name DP needs and a path DP gets from copy_from.
    if !path {
        state.resize(matcher.needle.len());
    } else {
        state.copy_from(parents.parent_state(matcher, index, entry_parent));
    }
    matcher.advance(state, index.names.get(entry.name), &mut temps.letters, true);
    let score = state.score(tier);
    debug_assert!(score.is_some(), "a subsequence match has a DP hit");
    hit.0 = score.unwrap_or(tier - HIT_SPAN);
    #[cfg(test)]
    {
        temps.tally[if path { PATH_DP } else { NAME_DP }] += 1;
    }
}
