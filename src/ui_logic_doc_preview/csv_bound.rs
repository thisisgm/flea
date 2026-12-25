//! Caps held CSV lines to a window around the viewport by dropping the parsed records farthest from it.
use super::phase::Parse;
use super::{Feed, LINE_CAP};
use std::cmp::Reverse;
use std::sync::Arc;

/// The most held lines kept in engine mode; matches code_view::HELD_CAP.
pub const HELD_CAP: usize = 4 * LINE_CAP;

/// Drops whole records of the last parse until the cap holds; `arrived` is the reply's first and last line, if it had any.
pub(super) fn bound_held(feed: &mut Feed, arrived: Option<(usize, usize)>) {
    if feed.parse_phase != Parse::Engine || !feed.frozen() || feed.held.len() <= HELD_CAP {
        return;
    }
    let (from, to) = feed.needed();
    let centre = (from + to) / 2;
    let table = &feed.table;
    // A record beside an open one or beside the reply stays, so a quote crossing that edge is never cut.
    let touches = |start: usize, end: usize, a: usize, b: usize| start <= b + 1 && a <= end + 1;
    let mut far: Vec<(usize, usize, usize)> = table
        .rows
        .iter()
        .map(|row| (row.line, row.line + row.span - 1, row.record))
        .filter(|&(start, end, record)| {
            record > feed.first_to
                && !(from..=to).contains(&record)
                && !arrived.is_some_and(|(a, b)| touches(start, end, a, b))
                && !table.open.iter().any(|o| touches(start, end, o.line, o.to))
        })
        .collect();
    far.sort_unstable_by_key(|&(start, _, record)| (centre.abs_diff(record), Reverse(start)));
    let held = Arc::make_mut(&mut feed.held);
    while held.len() > HELD_CAP {
        let Some((start, end, record)) = far.pop() else {
            break;
        };
        for line in start..=end {
            held.remove(&line);
        }
        // The next record now starts a run, and a run is parsed only from a line that carries its ordinal.
        if let Some(next) = held.get_mut(&(end + 1)) {
            next.record = Some(record + 1);
        }
    }
}
