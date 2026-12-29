use super::{
    dirsize::SortSizes,
    listing::Listing,
    meta::{stats_for, PreStat, Stat},
    sort::{directed, is_hidden, name_order, sortkeys},
};
use std::{cmp::Ordering, path::Path, time::Instant};

// The TUI keeps folders alphabetic before size-sorted files; folder display sizes stay viewport requests.
pub(crate) fn sort_with(
    l: &mut Listing,
    base: &Path,
    desc: bool,
    hidden_last: bool,
    prepared: PreStat<'_>,
) -> (f64, f64, SortSizes) {
    let (owned, ms) = match prepared {
        PreStat::Stats(_) => (None, 0.0),
        _ => {
            let (stats, ms) = stats_for(base, l);
            (Some(stats), ms)
        }
    };
    let stats: &[Stat] = match prepared {
        PreStat::Stats(stats) => stats,
        _ => owned.as_deref().unwrap_or(&[]),
    };
    let start = Instant::now();
    if l.len() >= sortkeys::KEYED_ROWS {
        let order = keyed(l, stats, desc, hidden_last);
        l.spans = order.into_iter().map(|i| l.spans[i as usize]).collect();
    } else {
        let mut indices: Vec<usize> = (0..l.len()).collect();
        indices.sort_by(|&a, &b| {
            if hidden_last {
                let hidden = is_hidden(l.name(a)).cmp(&is_hidden(l.name(b)));
                if hidden != Ordering::Equal {
                    return hidden;
                }
            }
            match (l.is_dir(a), l.is_dir(b)) {
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (true, true) => name_order(l.name(a).as_bytes(), l.name(b).as_bytes()),
                (false, false) => {
                    let order = stats[a]
                        .size
                        .cmp(&stats[b].size)
                        .then_with(|| name_order(l.name(a).as_bytes(), l.name(b).as_bytes()));
                    directed(order, desc)
                }
            }
        });
        l.spans = indices.into_iter().map(|i| l.spans[i]).collect();
    }
    (ms, start.elapsed().as_secs_f64() * 1000.0, Vec::new())
}

fn keyed(l: &Listing, stats: &[Stat], desc: bool, hidden_last: bool) -> Vec<u32> {
    const RANK_BITS: u32 = 2;
    let (low, high) = (0..l.len())
        .filter(|&row| !l.is_dir(row))
        .map(|row| stats[row].size)
        .fold((u64::MAX, 0u64), |(lo, hi), size| {
            (lo.min(size), hi.max(size))
        });
    let figure_bits = u64::BITS - high.saturating_sub(low).leading_zeros();
    let used = RANK_BITS + figure_bits;
    let bytes = |row: usize| l.name(row).as_bytes();
    sortkeys::order_directed(
        l.len(),
        |row| desc && !l.is_dir(row),
        None,
        bytes,
        |row| {
            let is_dir = l.is_dir(row);
            let rank = sortkeys::rank(l.name(row), is_dir, hidden_last);
            if is_dir {
                // Folders stay alphabetic (ascending) inside their visible/hidden block regardless of `desc`.
                let (head, tail) = sortkeys::name_key(bytes(row), 0, false);
                let name = ((u128::from(head) << 64) | u128::from(tail)) << 8;
                let key = (u128::from(rank) << (u128::BITS - RANK_BITS)) | (name >> RANK_BITS);
                ((key >> 64) as u64, key as u64)
            } else {
                let size = stats[row].size;
                let value = u128::from(if desc { high - size } else { size - low });
                let fields = (u128::from(rank) << figure_bits) | value;
                let (head, tail) = sortkeys::name_key(bytes(row), 0, desc);
                let name = ((u128::from(head) << 64) | u128::from(tail)) << 8;
                let key = (fields << (u128::BITS - used)) | (name >> used);
                ((key >> 64) as u64, key as u64)
            }
        },
    )
}

#[cfg(test)]
#[path = "tuifolders_tests.rs"]
mod tests;
