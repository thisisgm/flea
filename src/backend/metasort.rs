// The three orders the metadata pass makes possible, size, date and birth time; see AGENTS.md "Two-phase listing".
use crate::backend::dirsize::{
    sort_walk_known, walked_bytes, Known, SortSize, SortSizes, SORT_BUDGET_MS,
};
use crate::backend::extclass::classify;
use crate::backend::listing::{Listing, Span};
use crate::backend::meta::{stat_all_btime, stats_for, PreStat, Stat};
use crate::backend::proto::dircount::DirSizeMode;
use crate::backend::sort::{name_order, sortkeys, SortBy};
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

#[cfg(test)]
pub fn sort_by_stat_known(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
) -> (f64, f64, SortSizes) {
    sort_by_stat_mode(l, base, by, desc, hidden_last, known, DirSizeMode::Size)
}

pub fn sort_by_stat_mode(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
    dir_mode: DirSizeMode,
) -> (f64, f64, SortSizes) {
    sort_by_stat_prepared(
        l,
        base,
        by,
        desc,
        hidden_last,
        known,
        dir_mode,
        PreStat::None,
    )
}

// The outline path reads every group's figures in one pass and hands them in here.
#[allow(clippy::too_many_arguments)]
pub fn sort_by_stat_prepared(
    l: &mut Listing,
    base: &Path,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
    dir_mode: DirSizeMode,
    prepared: PreStat<'_>,
) -> (f64, f64, SortSizes) {
    let class = if matches!(by, SortBy::Size) && dir_mode == DirSizeMode::Size {
        classify(base)
    } else {
        ""
    };
    sort_by_stat_as_prepared(
        l,
        base,
        class,
        by,
        desc,
        hidden_last,
        known,
        dir_mode,
        prepared,
    )
}

// The class is a parameter so a test can sort a local tree as a share; only a size sort reads it.
#[cfg(test)]
fn sort_by_stat_as(
    l: &mut Listing,
    base: &Path,
    class: &str,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
) -> (f64, f64, SortSizes) {
    sort_by_stat_as_prepared(
        l,
        base,
        class,
        by,
        desc,
        hidden_last,
        known,
        DirSizeMode::Size,
        PreStat::None,
    )
}

#[allow(clippy::too_many_arguments)]
fn sort_by_stat_as_prepared(
    l: &mut Listing,
    base: &Path,
    class: &str,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
    dir_mode: DirSizeMode,
    prepared: PreStat<'_>,
) -> (f64, f64, SortSizes) {
    match prepared {
        PreStat::Stats(stats) => finish_sort(
            l,
            base,
            class,
            by,
            desc,
            hidden_last,
            known,
            dir_mode,
            stats,
            &[],
            0.0,
        ),
        PreStat::Born(born) => finish_sort(
            l,
            base,
            class,
            by,
            desc,
            hidden_last,
            known,
            dir_mode,
            &[],
            born,
            0.0,
        ),
        PreStat::None => {
            let (stats, born, pass_ms) = if matches!(by, SortBy::Btime) {
                let (born, pass_ms) = stat_all_btime(base, l);
                (Vec::new(), born, pass_ms)
            } else {
                let (stats, pass_ms) = stats_for(base, l);
                (stats, Vec::new(), pass_ms)
            };
            finish_sort(
                l,
                base,
                class,
                by,
                desc,
                hidden_last,
                known,
                dir_mode,
                &stats,
                &born,
                pass_ms,
            )
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_sort(
    l: &mut Listing,
    base: &Path,
    class: &str,
    by: SortBy,
    desc: bool,
    hidden_last: bool,
    known: &Known,
    dir_mode: DirSizeMode,
    stats: &[Stat],
    born: &[Option<(i64, u32)>],
    mut pass_ms: f64,
) -> (f64, f64, SortSizes) {
    let walked = match by {
        SortBy::Size if dir_mode == DirSizeMode::Size => {
            let t = Instant::now();
            let walked = sort_walk_known(
                base,
                class,
                l,
                stats,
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
    let order = if l.len() < sortkeys::KEYED_ROWS {
        compared(l, stats, born, &walked, by, desc, hidden_last)
    } else {
        keyed(l, stats, born, &walked, by, desc, hidden_last)
    };
    let seed: SortSizes = if matches!(by, SortBy::Size) && !walked.is_empty() {
        order.iter().map(|&i| walked[i as usize]).collect()
    } else {
        Vec::new()
    };
    let spans: Vec<Span> = order.iter().map(|&i| l.spans[i as usize]).collect();
    l.spans = spans;
    (pass_ms, t.elapsed().as_secs_f64() * 1000.0, seed)
}

// One row's size or date as a number that orders as the figure itself does.
pub(super) fn figure(
    l: &Listing,
    stats: &[Stat],
    born: &[Option<(i64, u32)>],
    walked: &[Option<SortSize>],
    by: SortBy,
    row: usize,
) -> u128 {
    // Flipping the sign bit orders dates before 1970 below the later ones.
    const SIGN: u64 = 1 << 63;
    match by {
        SortBy::Size if l.is_dir(row) => walked_bytes(walked, row).into(),
        SortBy::Size => stats[row].size.into(),
        SortBy::Mtime => (stats[row].mtime as u64 ^ SIGN).into(),
        // An unavailable birth time is 0, below every known one, as Option orders it.
        SortBy::Btime => born[row].map_or(0, |(secs, nanos)| {
            (1 << 96) | (u128::from(secs as u64 ^ SIGN) << 32) | u128::from(nanos)
        }),
        SortBy::Name => 0,
    }
}

// The rank, then the figure packed to its live bit width, with the name filling every remaining bit.
fn keyed(
    l: &Listing,
    stats: &[Stat],
    born: &[Option<(i64, u32)>],
    walked: &[Option<SortSize>],
    by: SortBy,
    desc: bool,
    hidden_last: bool,
) -> Vec<u32> {
    const RANK_BITS: u32 = 2;
    let (low, high) = (0..l.len())
        .map(|row| figure(l, stats, born, walked, by, row))
        .fold((u128::MAX, 0), |(low, high), value| {
            (low.min(value), high.max(value))
        });
    let figure_bits = u128::BITS - high.saturating_sub(low).leading_zeros();
    let used = RANK_BITS + figure_bits;
    let bytes = |row: usize| l.name(row).as_bytes();
    let shared = sortkeys::shared_prefix((0..l.len()).map(bytes));
    sortkeys::order_named(
        l.len(),
        desc,
        None,
        bytes,
        |row| {
            let value = figure(l, stats, born, walked, by, row);
            let value = if desc { high - value } else { value - low };
            let rank = sortkeys::rank(l.name(row), l.is_dir(row), hidden_last);
            let fields = (u128::from(rank) << figure_bits) | value;
            let key = if used < u128::BITS {
                let (head, tail) = sortkeys::name_key(&bytes(row)[shared..], 0, desc);
                let name = ((u128::from(head) << 64) | u128::from(tail)) << 8;
                (fields << (u128::BITS - used)) | (name >> used)
            } else {
                fields
            };
            ((key >> 64) as u64, key as u64)
        },
    )
}

fn compared(
    l: &Listing,
    stats: &[Stat],
    born: &[Option<(i64, u32)>],
    walked: &[Option<SortSize>],
    by: SortBy,
    desc: bool,
    hidden_last: bool,
) -> Vec<u32> {
    let mut order: Vec<u32> = (0..l.len() as u32).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (a as usize, b as usize);
        // Neither the hidden nor the folder partition reverses; desc is the exact reverse of asc inside each, tie-break included.
        let rank = |row: usize| sortkeys::rank(l.name(row), l.is_dir(row), hidden_last);
        rank(a).cmp(&rank(b)).then_with(|| match desc {
            true => key_order(l, stats, born, walked, by, b, a),
            false => key_order(l, stats, born, walked, by, a, b),
        })
    });
    order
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
