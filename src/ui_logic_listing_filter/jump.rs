//! Fuzzy jump matching and match-index cycling over a full listing without filtering any rows out.
use super::matcher::{Fit, Matcher};

/// All matching listing rows in ascending order plus the index inside `rows` of the best-ranked match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpMatches {
    pub rows: Vec<usize>,
    pub best: Option<usize>,
}

type ExactRank = (u8, u8, u8, i32, usize, usize);

fn is_boundary(name: &str, char_pos: usize) -> bool {
    if char_pos == 0 {
        return true;
    }
    let Some(prev) = name.chars().nth(char_pos - 1) else {
        return false;
    };
    matches!(prev, '/' | '-' | '_' | '.' | ' ')
}

fn rank_better(candidate: ExactRank, best: Option<(ExactRank, usize)>) -> bool {
    best.is_none_or(|(top, _)| candidate < top)
}

/// None for an empty query; otherwise every matching row in ascending listing order and the best match index.
pub fn fuzzy_jump<'a, I>(query: &str, rows: I) -> Option<JumpMatches>
where
    I: IntoIterator<Item = (usize, &'a str)>,
{
    let mut matcher = Matcher::new(query)?;
    let wildcard = query.contains(['*', '?']);
    let mut matched: Vec<usize> = Vec::new();
    let mut best: Option<(ExactRank, usize)> = None;
    let mut typos: Vec<(usize, &'a str, Fit)> = Vec::new();

    for (row, name) in rows {
        if wildcard {
            if matcher.holds(name) {
                if best.is_none() {
                    best = Some(((0, 0, 0, 0, name.len(), row), matched.len()));
                }
                matched.push(row);
            }
            continue;
        }
        let fit = matcher.screen(name);
        if matcher.may_hold(fit)
            && let Some(run) = matcher.exact(name)
        {
            let not_prefix = u8::from(run.start != 0);
            let not_boundary = u8::from(!is_boundary(name, run.start));
            let can_beat = best.is_none_or(|(top, _)| {
                (0, not_prefix, not_boundary) <= (top.0, top.1, top.2)
            });
            if can_beat {
                let score = matcher.subsequence_score(name, fit).unwrap_or(0);
                let rank = (0, not_prefix, not_boundary, -score, name.len(), row);
                if rank_better(rank, best) {
                    best = Some((rank, matched.len()));
                }
            }
            matched.push(row);
            continue;
        }
        if fit == Fit::Subsequence {
            if best.is_none_or(|(top, _)| top.0 >= 1)
                && let Some(score) = matcher.subsequence_score(name, fit)
            {
                let rank = (1, 0, 0, -score, name.len(), row);
                if rank_better(rank, best) {
                    best = Some((rank, matched.len()));
                }
            }
            matched.push(row);
            continue;
        }
        if fit == Fit::Folded
            && let Some(score) = matcher.subsequence_score(name, fit)
        {
            if best.is_none_or(|(top, _)| top.0 >= 1) {
                let rank = (1, 0, 0, -score, name.len(), row);
                if rank_better(rank, best) {
                    best = Some((rank, matched.len()));
                }
            }
            matched.push(row);
            continue;
        }
        if matched.is_empty() && fit != Fit::No {
            typos.push((row, name, fit));
        }
    }

    if !matched.is_empty() {
        return Some(JumpMatches {
            rows: matched,
            best: best.map(|(_, at)| at),
        });
    }

    let mut best_typo: Option<((u8, i32, usize), usize)> = None;
    for (row, name, fit) in typos {
        if let Some((edits, score)) = matcher.typo_rank_fitting(name, fit) {
            let key = (edits, -score, row);
            if best_typo.is_none_or(|(top, _)| key < top) {
                best_typo = Some((key, matched.len()));
            }
            matched.push(row);
        }
    }

    Some(JumpMatches {
        rows: matched,
        best: best_typo.map(|(_, at)| at),
    })
}

/// 0-based position of `cursor` inside ascending `rows`, if the cursor stands on a match.
pub fn position_of(rows: &[usize], cursor: Option<usize>) -> Option<usize> {
    let cursor = cursor?;
    rows.binary_search(&cursor).ok()
}

/// Next matching `(listing_row, match_index)` strictly after `cursor`, wrapping to the first match.
pub fn next_match(rows: &[usize], cursor: Option<usize>) -> Option<(usize, usize)> {
    if rows.is_empty() {
        return None;
    }
    let idx = match cursor {
        None => 0,
        Some(cursor) => {
            let next = rows.partition_point(|&row| row <= cursor);
            if next < rows.len() {
                next
            } else {
                0
            }
        }
    };
    Some((rows[idx], idx))
}

/// Previous matching `(listing_row, match_index)` strictly before `cursor`, wrapping to the last match.
pub fn prev_match(rows: &[usize], cursor: Option<usize>) -> Option<(usize, usize)> {
    if rows.is_empty() {
        return None;
    }
    let idx = match cursor {
        None => rows.len() - 1,
        Some(cursor) => {
            let at = rows.partition_point(|&row| row < cursor);
            if at > 0 {
                at - 1
            } else {
                rows.len() - 1
            }
        }
    };
    Some((rows[idx], idx))
}
