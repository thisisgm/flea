//! How many names two listings of one folder do not share.
use super::Listing;
use foldhash::quality::RandomState;
use std::collections::HashSet;

// How far one side looks ahead for the other's name before both rows count as unmatched.
const LOOK_AHEAD: usize = 8;
// Past this many unmatched rows the two orders differ too much for a walk, and the whole set is compared.
const UNMATCHED_LIMIT: usize = 1024;

// Added plus removed names between two listings of one path, so a reload names rows changed rather than net delta.
pub fn changed_count(old: &Listing, new: &Listing) -> usize {
    // A gio listing can hold two rows with one lossy name, which only the set counts once.
    if old.gio_meta.is_empty()
        && new.gio_meta.is_empty()
        && let Some((removed, added)) = unmatched(old, new)
    {
        return set_difference(&removed, &added);
    }
    set_difference(&names(old), &names(new))
}

fn names(listing: &Listing) -> Vec<&str> {
    (0..listing.len()).map(|row| listing.name(row)).collect()
}

// One pass over two listings in one order; a row that moved is unmatched on both sides and cancels in the set.
fn unmatched<'a>(old: &'a Listing, new: &'a Listing) -> Option<(Vec<&'a str>, Vec<&'a str>)> {
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    let (mut left, mut right) = (0, 0);
    while left < old.len() && right < new.len() {
        let (was, is) = (old.name(left), new.name(right));
        if was == is {
            left += 1;
            right += 1;
            continue;
        }
        if removed.len() + added.len() > UNMATCHED_LIMIT {
            return None;
        }
        let ahead = (1..=LOOK_AHEAD).find_map(|step| {
            if right + step < new.len() && new.name(right + step) == was {
                Some((0, step))
            } else if left + step < old.len() && old.name(left + step) == is {
                Some((step, 0))
            } else {
                None
            }
        });
        let (skip_old, skip_new) = ahead.unwrap_or((1, 1));
        removed.extend((left..left + skip_old).map(|row| old.name(row)));
        added.extend((right..right + skip_new).map(|row| new.name(row)));
        left += skip_old;
        right += skip_new;
    }
    removed.extend((left..old.len()).map(|row| old.name(row)));
    added.extend((right..new.len()).map(|row| new.name(row)));
    Some((removed, added))
}

fn set_difference(old: &[&str], new: &[&str]) -> usize {
    let mut missing = HashSet::with_capacity_and_hasher(old.len(), RandomState::default());
    missing.extend(old.iter().copied());
    let added = new.iter().filter(|name| !missing.remove(**name)).count();
    added + missing.len()
}

#[cfg(test)]
#[path = "listingdiff_tests.rs"]
mod tests;
