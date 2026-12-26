//! Orders needed by the optional yazi preset, over the same listing snapshot.
#[cfg(test)]
use super::sort::{cmp_extension, name_order};
use super::{
    listing::Listing,
    sort::{roworder, sortkeys},
};
#[cfg(test)]
use std::cmp::Ordering;
use std::{hash::BuildHasher, time::Instant};

#[cfg(test)]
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
    let extensions = (by == "extension").then(|| roworder::extensions(l));
    let random = std::collections::hash_map::RandomState::new();
    // A rank is fixed before comparison, so this is a total order and window reads never reshuffle.
    let ranks: Vec<u64> = if by == "random" {
        (0..l.len()).map(|i| random.hash_one(l.name(i))).collect()
    } else {
        Vec::new()
    };
    let order = roworder::order(
        l,
        desc,
        |row| sortkeys::rank(l.name(row), folders && l.is_dir(row), hidden_last),
        |row| ranks.get(row).map_or(0, |&rank| rank.into()),
        extensions.as_ref(),
    );
    l.spans = order.iter().map(|&row| l.spans[row as usize]).collect();
    start.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
#[path = "paritysort_tests.rs"]
mod tests;
