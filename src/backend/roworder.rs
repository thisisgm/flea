//! The orders whose key is more than a name: each row's fields are read once, then packed into one sortkeys key.
use super::{extension, finder_cmp, sortkeys};
#[cfg(test)]
use super::{directed, name_order};
use crate::backend::listing::Listing;
use crate::backend::mime::{Db, HashMap};
use crate::backend::mimelookups::Lookups;
use std::cmp::Ordering;

// A part is three bits: hidden, file, and not an image.
const PART_BITS: u32 = 3;

// The distinct strings of a listing as dense ranks, so rows compare as integers in the order their strings do.
pub struct Ranks<'a> {
    // 0 for a row without a string, otherwise one past its place in `distinct`.
    of: Vec<u32>,
    distinct: Vec<&'a str>,
}

impl<'a> Ranks<'a> {
    // Each core reads its own share with its own reader; strings `compare` calls equal share a rank.
    fn new<R: FnMut(usize) -> Option<&'a str>>(
        rows: usize,
        reader: impl Fn() -> R + Sync,
        compare: impl Fn(&str, &str) -> Ordering,
    ) -> Self {
        let mut of = vec![0u32; rows];
        let share = rows.div_ceil(sortkeys::workers(rows)).max(1);
        let mut tables: Vec<Vec<&'a str>> = vec![Vec::new(); rows.div_ceil(share)];
        let read = |first: usize, slots: &mut [u32], table: &mut Vec<&'a str>| {
            let mut text = reader();
            let mut seen: HashMap<&'a str, u32> = HashMap::default();
            for (offset, slot) in slots.iter_mut().enumerate() {
                if let Some(text) = text(first + offset) {
                    *slot = *seen.entry(text).or_insert_with(|| {
                        table.push(text);
                        table.len() as u32
                    });
                }
            }
        };
        if let [table] = tables.as_mut_slice() {
            read(0, &mut of, table);
        } else {
            let read = &read;
            std::thread::scope(|scope| {
                for (index, (slots, table)) in of.chunks_mut(share).zip(&mut tables).enumerate() {
                    scope.spawn(move || read(index * share, slots, table));
                }
            });
        }
        let mut found: Vec<(&'a str, usize, usize)> = Vec::new();
        for (index, table) in tables.iter().enumerate() {
            found.extend(
                table
                    .iter()
                    .enumerate()
                    .map(|(at, text)| (*text, index, at + 1)),
            );
        }
        found.sort_by(|a, b| compare(a.0, b.0));
        let mut ranks: Vec<Vec<u32>> = tables
            .iter()
            .map(|table| vec![0; table.len() + 1])
            .collect();
        let mut distinct: Vec<&'a str> = Vec::new();
        for (text, index, at) in found {
            if distinct
                .last()
                .is_none_or(|last| compare(last, text) != Ordering::Equal)
            {
                distinct.push(text);
            }
            ranks[index][at] = distinct.len() as u32;
        }
        for (slots, ranks) in of.chunks_mut(share).zip(&ranks) {
            for slot in slots {
                *slot = ranks[*slot as usize];
            }
        }
        Ranks { of, distinct }
    }

    pub fn rank(&self, row: usize) -> u32 {
        self.of[row]
    }

    pub fn text(&self, row: usize) -> Option<&'a str> {
        let at = self.of[row].checked_sub(1)?;
        self.distinct.get(at as usize).copied()
    }
}

pub fn kinds<'a>(l: &Listing, mime: &'a Db) -> Ranks<'a> {
    let reader = || {
        let mut types = Lookups::new(mime);
        move |row| {
            Some(if l.is_dir(row) {
                "inode/directory"
            } else {
                types
                    .lookup(l.name(row))
                    .unwrap_or("application/octet-stream")
            })
        }
    };
    Ranks::new(l.len(), reader, |a, b| a.cmp(b))
}

// File extensions in Finder order; `order` reserves rank 0 for folders and shifts files by one.
pub fn extensions(l: &Listing) -> Ranks<'_> {
    let reader = || {
        |row| {
            if l.is_dir(row) {
                None
            } else {
                extension(l.name(row))
            }
        }
    };
    Ranks::new(l.len(), reader, |a, b| {
        finder_cmp(a.as_bytes(), b.as_bytes())
    })
}

// Rows by part, which never reverses, then figure, extension and name, which all reverse for `desc`.
pub fn order(
    l: &Listing,
    desc: bool,
    part: impl Fn(usize) -> u8 + Sync,
    figure: impl Fn(usize) -> u128 + Sync,
    extensions: Option<&Ranks>,
) -> Vec<u32> {
    let bytes = |row: usize| l.name(row).as_bytes();
    let shared = sortkeys::shared_prefix((0..l.len()).map(bytes));
    let name = |row: usize, desc: bool| sortkeys::name_key(&bytes(row)[shared..], 0, desc);
    let figures = (0..l.len()).map(&figure);
    let (low, high) = figures.fold((u128::MAX, 0), |(low, high), figure| {
        (low.min(figure), high.max(figure))
    });
    // Folders precede files inside the reversible extension key: 0 for folders, 1 for files without an extension, and 2..= for extensions.
    let last = extensions.map_or(0, |extensions| extensions.distinct.len() as u32 + 1);
    let figure_bits = u128::BITS - high.saturating_sub(low).leading_zeros();
    let extension_bits = u32::BITS - last.leading_zeros();
    let used = PART_BITS + figure_bits + extension_bits;
    sortkeys::order_named(
        l.len(),
        desc,
        None,
        bytes,
        |row| {
            let extension = extensions.map_or(0, |extensions| {
                if l.is_dir(row) {
                    0
                } else {
                    extensions.rank(row) + 1
                }
            });
            let (figure, extension) = if desc {
                (high - figure(row), last - extension)
            } else {
                (figure(row) - low, extension)
            };
            let fields = (((u128::from(part(row)) << figure_bits) | figure) << extension_bits)
                | u128::from(extension);
            // The name key leads with a zero byte; without it the name fills the bits the fields leave, and a cut key still orders.
            let key = if used < u128::BITS {
                let (head, tail) = name(row, desc);
                let name = ((u128::from(head) << 64) | u128::from(tail)) << 8;
                (fields << (u128::BITS - used)) | (name >> used)
            } else {
                fields
            };
            ((key >> 64) as u64, key as u64)
        },
    )
}

#[cfg(test)]
#[path = "roworder_tests.rs"]
mod tests;
