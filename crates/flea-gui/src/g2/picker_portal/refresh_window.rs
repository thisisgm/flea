//! Resolve the visible viewport before publishing the refreshed listing.
use super::{filter, Held, RowFacts};
use std::{collections::BTreeMap, ops::Range};

pub(super) struct Request {
    pub(super) start: usize,
    pub(super) count: usize,
    pub(super) missing: Vec<usize>,
}

pub(super) fn required_window(
    held: &Held,
    shown: Option<&[usize]>,
    cursor: Option<usize>,
    visible: Range<usize>,
    count: usize,
    retained: &mut BTreeMap<usize, RowFacts>,
) -> Option<Request> {
    if filter::shown_total(shown, held.total) == 0 {
        retained.clear();
        return None;
    }
    let rows = || visible.clone().filter_map(|at| filter::at(shown, at));
    let mut drawn = rows();
    let bounds = drawn
        .next()
        .map(|first| drawn.fold((first, first), |(lo, hi), row| (lo.min(row), hi.max(row))));
    if let Some((lo, hi)) = bounds
        && hi - lo >= count
    {
        let mut indices: Vec<_> = rows().collect();
        indices.sort_unstable();
        retained.retain(|index, _| indices.binary_search(index).is_ok());
        for &index in &indices {
            if let Some(row) = held.row(index) {
                retained.entry(index).or_insert_with(|| {
                    let mut row = row.clone();
                    row.listing_index = Some(index);
                    row
                });
            }
        }
        if let Some(cursor) = cursor.filter(|&index| held.row(index).is_none()) {
            return Some(Request {
                start: cursor.saturating_sub(count / 2),
                count,
                missing: vec![cursor],
            });
        }
        let mut missing = indices
            .into_iter()
            .filter(|index| !retained.contains_key(index));
        let start = missing.next()?;
        let missing: Vec<_> = std::iter::once(start)
            .chain(missing.take_while(|&index| index - start < count))
            .collect();
        let end = missing.last().copied().unwrap_or(start);
        return Some(Request {
            start,
            count: end - start + 1,
            missing,
        });
    }

    retained.clear();
    let bounds = match (bounds, cursor) {
        (Some((lo, hi)), Some(row)) => {
            let combined = (lo.min(row), hi.max(row));
            if combined.1 - combined.0 < count {
                Some(combined)
            } else if held.row(row).is_none() {
                Some((row, row))
            } else {
                bounds
            }
        }
        (None, Some(row)) => Some((row, row)),
        _ => bounds,
    };
    let (lo, hi) = bounds?;
    if held.row(lo).is_some() && held.row(hi).is_some() {
        return None;
    }
    let missing = (lo..=hi)
        .filter(|&index| held.row(index).is_none())
        .collect();
    Some(Request {
        start: lo.saturating_sub((count - (hi - lo + 1)) / 2),
        count,
        missing,
    })
}
