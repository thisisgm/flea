//! Orders needed by the optional yazi preset, over the same listing snapshot.
use super::{
    listing::Listing,
    sort::{cmp_extension, name_order},
};
use std::{cmp::Ordering, hash::BuildHasher, time::Instant};

fn compare_row(
    l: &Listing,
    by: &str,
    ranks: &[u64],
    flags: (bool, bool, bool),
    a: usize,
    b: usize,
) -> Ordering {
    let (desc, folders, hidden_last) = flags;
    if hidden_last {
        let hidden = super::sort::is_hidden(l.name(a)).cmp(&super::sort::is_hidden(l.name(b)));
        if hidden != Ordering::Equal {
            return hidden;
        }
    }
    if folders {
        let group = l.is_dir(b).cmp(&l.is_dir(a));
        if group != Ordering::Equal {
            return group;
        }
    }
    let order = match by {
        // Folders precede files in ascending extension order so mixed listings stay a total order.
        "extension" => l.is_dir(b).cmp(&l.is_dir(a)).then_with(|| {
            if l.is_dir(a) {
                Ordering::Equal
            } else {
                cmp_extension(l.name(a), l.name(b))
            }
        }),
        "random" => ranks[a].cmp(&ranks[b]),
        _ => unreachable!(),
    }
    .then_with(|| name_order(l.name(a).as_bytes(), l.name(b).as_bytes()));
    if desc {
        order.reverse()
    } else {
        order
    }
}

pub fn sort(l: &mut Listing, by: &str, desc: bool, folders: bool, hidden_last: bool) -> f64 {
    let start = Instant::now();
    let mut indices: Vec<_> = (0..l.len()).collect();
    let random = std::collections::hash_map::RandomState::new();
    // A rank is fixed before comparison, so this is a total order and window reads never reshuffle.
    let ranks: Vec<_> = if by == "random" {
        (0..l.len()).map(|i| random.hash_one(l.name(i))).collect()
    } else {
        Vec::new()
    };
    indices.sort_by(|&a, &b| compare_row(l, by, &ranks, (desc, folders, hidden_last), a, b));
    l.spans = indices.into_iter().map(|i| l.spans[i]).collect();
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
#[path = "paritysort_tests.rs"]
mod tests;
