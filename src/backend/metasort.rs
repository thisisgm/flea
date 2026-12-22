// The three orders the metadata pass makes possible, size, date and birth time; see AGENTS.md "Two-phase listing".
use crate::backend::dirsize::{
    sort_walk_known, walked_bytes, Known, SortSize, SortSizes, SORT_BUDGET_MS,
};
use crate::backend::extclass::classify;
use crate::backend::listing::{Listing, Span};
use crate::backend::meta::{stat_all, stat_all_btime, Stat};
use crate::backend::sort::{name_order, SortBy};
use std::cmp::Ordering;
use std::path::Path;
use std::time::{Duration, Instant};

// A size sort walks folders under one shared deadline and returns those sizes in final row order.
#[cfg(test)]
pub fn sort_by_stat(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
) -> (f64, f64, SortSizes) {
    sort_by_stat_known(l, base, by, desc, hidden_last, &Known::new())
}

pub fn sort_by_stat_known(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
) -> (f64, f64, SortSizes) {
    let class = if matches!(by, SortBy::Size) {
        classify(base)
    } else {
        ""
    };
    sort_by_stat_as(l, base, class, by, desc, hidden_last, known)
}

// The class is a parameter so a test can sort a local tree as a share; only a size sort reads it.
fn sort_by_stat_as(
    l: &mut Listing,
    base: &Path,
    class: &str,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
) -> (f64, f64, SortSizes) {
    let (stats, born, mut pass_ms) = if matches!(by, SortBy::Btime) {
        let (born, pass_ms) = stat_all_btime(base, l);
        (Vec::new(), born, pass_ms)
    } else {
        let (stats, pass_ms) = stat_all(base, l);
        (stats, Vec::new(), pass_ms)
    };
    let walked = match by {
        SortBy::Size => {
            let t = Instant::now();
            let walked = sort_walk_known(
                base,
                class,
                l,
                &stats,
                t + Duration::from_millis(SORT_BUDGET_MS),
                known,
            );
            pass_ms += t.elapsed().as_secs_f64() * 1000.0;
            walked
        }
        _ => Vec::new(),
    };
    let t = Instant::now();
    // An index is sorted and the spans gathered after it, so Span stays the 8 bytes every listing pays.
    let mut order: Vec<u32> = (0..l.len() as u32).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (a as usize, b as usize);
        // Hidden entries follow every visible one in both directions, outside the folder grouping, and no partition here reverses.
        if hidden_last {
            match (
                super::sort::is_hidden(l.name(a)),
                super::sort::is_hidden(l.name(b)),
            ) {
                (true, false) => return Ordering::Greater,
                (false, true) => return Ordering::Less,
                _ => {}
            }
        }
        match (l.is_dir(a), l.is_dir(b)) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            // desc is the exact reverse of asc inside each group, tie-break included, as name's is.
            _ if desc => key_order(l, &stats, &born, &walked, by, b, a),
            _ => key_order(l, &stats, &born, &walked, by, a, b),
        }
    });
    let seed: SortSizes = match by {
        SortBy::Size => order.iter().map(|&i| walked[i as usize]).collect(),
        _ => Vec::new(),
    };
    let spans: Vec<Span> = order.iter().map(|&i| l.spans[i as usize]).collect();
    l.spans = spans;
    (pass_ms, t.elapsed().as_secs_f64() * 1000.0, seed)
}

// Inside one group: the key, then the name, so two equal sizes list the same way every run.
fn key_order(
    l: &Listing,
    stats: &[Stat],
    born: &[Option<(i64, u32)>],
    walked: &[Option<SortSize>],
    by: SortBy,
    a: usize,
    b: usize,
) -> Ordering {
    let by_key = match by {
        // A folder orders by its walked recursive size, the same number dirsized reports.
        SortBy::Size if l.is_dir(a) => walked_bytes(walked, a).cmp(&walked_bytes(walked, b)),
        SortBy::Size => stats[a].size.cmp(&stats[b].size),
        SortBy::Mtime => stats[a].mtime.cmp(&stats[b].mtime),
        SortBy::Btime => born[a].cmp(&born[b]),
        // sort_listing routes name to sort_by_name, so this arm never runs; Equal would still be name order.
        SortBy::Name => Ordering::Equal,
    };
    match by_key {
        Ordering::Equal => name_order(l.name(a).as_bytes(), l.name(b).as_bytes()),
        other => other,
    }
}

#[cfg(test)]
#[path = "metasort_tests.rs"]
mod tests;
