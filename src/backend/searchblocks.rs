// Directory ancestry and contiguous-span membership for dense, locally mutable blocks.
use super::searchnames::{lookup_len, slot, table, Names, Refusal, Seeded, EMPTY};
use std::collections::HashMap;
use std::hash::BuildHasher;

// Reserve the top two bits of Row::parent_flags for RowFlags and 0x3FFF_FFFF for EMPTY.
pub(crate) const MAX_DIR_ID: u32 = (1 << 30) - 2;

struct Directory {
    name: u32,
    parent: u32,
    text_len: u32,
    start: u32,
    end: u32,
    child: u32,
    sibling: u32,
}

const _: () = assert!(std::mem::size_of::<Directory>() == 28);

pub(crate) struct Blocks {
    dirs: Vec<Directory>,
    bits: Vec<u64>,
    lookup: Vec<u32>,
    hash: Seeded,
    root: (u32, u32),
    extra: HashMap<u32, Vec<(u32, u32)>, Seeded>,
    child: u32,
}

impl Blocks {
    pub(crate) fn new() -> Self {
        Self {
            dirs: Vec::new(),
            bits: Vec::new(),
            lookup: Vec::new(),
            hash: Seeded::default(),
            root: (0, 0),
            extra: HashMap::default(),
            child: EMPTY,
        }
    }

    fn rebuild_lookup(&mut self, count: usize) -> Result<(), Refusal> {
        let mut lookup = table(lookup_len(count)?)?;
        for (id, dir) in self.dirs.iter().enumerate() {
            let at = slot(&lookup, self.hash.hash_one((dir.parent, dir.name)), |_| {
                false
            });
            lookup[at] = id as u32;
        }
        self.lookup = lookup;
        Ok(())
    }

    pub(crate) fn directory(
        &mut self,
        names: &Names,
        parent: u32,
        name: u32,
    ) -> Result<u32, Refusal> {
        if self.lookup.is_empty() && !self.dirs.is_empty() {
            self.rebuild_lookup(self.dirs.len() + 1)?;
        }
        let hash = self.hash.hash_one((parent, name));
        if !self.lookup.is_empty() {
            let at = slot(&self.lookup, hash, |id| {
                let dir = &self.dirs[id as usize];
                (dir.parent, dir.name) == (parent, name)
            });
            if self.lookup[at] != EMPTY {
                return Ok(self.lookup[at]);
            }
        }
        let id = u32::try_from(self.dirs.len())
            .ok()
            .filter(|&id| id <= MAX_DIR_ID)
            .ok_or("capacity")?;
        let text_len = self
            .text_len(parent)
            .checked_add(u32::from(parent != EMPTY))
            .and_then(|len| len.checked_add(display_len(names.get(name)) as u32))
            .ok_or("capacity")?;
        if (self.dirs.len() + 1) * 4 > self.lookup.len() * 3 {
            self.rebuild_lookup(self.dirs.len() + 1)?;
        }
        self.dirs.try_reserve(1).map_err(|_| "allocation")?;
        self.bits.try_reserve(1).map_err(|_| "allocation")?;
        let at = slot(&self.lookup, hash, |_| false);
        let sibling = if parent == EMPTY {
            self.child
        } else {
            self.dirs[parent as usize].child
        };
        let bits = names.bits(name as usize) | super::searchbits::mask(b"/") | self.bits(parent);
        self.dirs.push(Directory {
            name,
            parent,
            text_len,
            start: 0,
            end: 0,
            child: EMPTY,
            sibling,
        });
        self.bits.push(bits);
        if parent == EMPTY {
            self.child = id;
        } else {
            self.dirs[parent as usize].child = id;
        }
        self.lookup[at] = id;
        Ok(id)
    }

    pub(crate) fn finish(&mut self) {
        self.lookup = Vec::new();
        self.dirs.shrink_to_fit();
        self.bits.shrink_to_fit();
        self.extra.shrink_to_fit();
    }

    #[cfg(test)]
    pub(crate) fn lookup_capacity(&self) -> usize {
        self.lookup.capacity()
    }

    pub(crate) fn text_len(&self, dir: u32) -> u32 {
        if dir == EMPTY {
            0
        } else {
            self.dirs[dir as usize].text_len
        }
    }

    // Names and ancestry are immutable until reclamation builds a new directory arena.
    pub(crate) fn bits(&self, dir: u32) -> u64 {
        if dir == EMPTY {
            0
        } else {
            self.bits[dir as usize]
        }
    }

    fn span(&self, dir: u32) -> (u32, u32) {
        if dir == EMPTY {
            self.root
        } else {
            let dir = &self.dirs[dir as usize];
            (dir.start, dir.end)
        }
    }

    fn set_span(&mut self, dir: u32, span: (u32, u32)) {
        if dir == EMPTY {
            self.root = span;
        } else {
            let dir = &mut self.dirs[dir as usize];
            (dir.start, dir.end) = span;
        }
    }

    fn take_extra(&mut self, dir: u32) -> (u32, u32) {
        let Some(spans) = self.extra.get_mut(&dir) else {
            return (0, 0);
        };
        let next = spans.pop().unwrap_or((0, 0));
        if spans.is_empty() {
            self.extra.remove(&dir);
        }
        next
    }

    pub(crate) fn add_row(&mut self, dir: u32, row: u32) {
        let (start, end) = self.span(dir);
        if start == end {
            self.set_span(dir, (row, row + 1));
            return;
        }
        if row == end {
            self.set_span(dir, (start, end + 1));
            return;
        }
        if row + 1 == start {
            self.set_span(dir, (row, end));
            return;
        }
        let spans = self.extra.entry(dir).or_default();
        if let Some((ls, le)) = spans.last_mut() {
            if row == *le {
                *le += 1;
                return;
            }
            if row + 1 == *ls {
                *ls = row;
                return;
            }
        }
        spans.push((row, row + 1));
    }

    pub(crate) fn remove_row(&mut self, dir: u32, row: u32) {
        let (start, end) = self.span(dir);
        if start <= row && row < end {
            if row + 1 == end {
                let next = if start == row {
                    self.take_extra(dir)
                } else {
                    (start, row)
                };
                self.set_span(dir, next);
            } else if row == start {
                self.set_span(dir, (start + 1, end));
            } else {
                self.set_span(dir, (start, row));
                self.extra.entry(dir).or_default().push((row + 1, end));
            }
            return;
        }
        let Some(spans) = self.extra.get_mut(&dir) else {
            debug_assert!(false, "removed row missing from directory spans");
            return;
        };
        let Some(at) = spans.iter().position(|&(s, e)| s <= row && row < e) else {
            debug_assert!(false, "removed row missing from directory extra spans");
            return;
        };
        let (s, e) = spans[at];
        if s == row && row + 1 == e {
            spans.swap_remove(at);
            if spans.is_empty() {
                self.extra.remove(&dir);
            }
        } else if row + 1 == e {
            spans[at] = (s, row);
        } else if row == s {
            spans[at] = (row + 1, e);
        } else {
            spans[at] = (s, row);
            spans.push((row + 1, e));
        }
    }

    pub(crate) fn first_row(&self, dir: u32) -> Option<u32> {
        let (start, end) = self.span(dir);
        (start < end).then_some(start)
    }

    pub(crate) fn dir_rows(&self, dir: u32) -> impl Iterator<Item = u32> + '_ {
        let (start, end) = self.span(dir);
        let extra = self.extra.get(&dir).map_or(&[][..], Vec::as_slice);
        (start..end).chain(extra.iter().flat_map(|&(s, e)| s..e))
    }

    pub(crate) fn dir_spans_desc(&self, dir: u32) -> Vec<(u32, u32)> {
        let (start, end) = self.span(dir);
        if start == end {
            return Vec::new();
        }
        let mut spans = Vec::with_capacity(1 + self.extra.get(&dir).map_or(0, Vec::len));
        spans.push((start, end));
        if let Some(extra) = self.extra.get(&dir) {
            spans.extend_from_slice(extra);
        }
        spans.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        spans
    }

    // The scope has no row; other directory identities live in their containing block.
    pub(crate) fn identity(&self, dir: u32) -> Option<(u32, u32)> {
        if dir == EMPTY {
            return None;
        }
        let dir = &self.dirs[dir as usize];
        Some((dir.parent, dir.name))
    }

    pub(crate) fn children(&self, dir: u32) -> Vec<u32> {
        let mut child = if dir == EMPTY {
            self.child
        } else {
            self.dirs[dir as usize].child
        };
        let mut children = Vec::new();
        while child != EMPTY {
            children.push(child);
            child = self.dirs[child as usize].sibling;
        }
        children
    }

    pub(crate) fn ancestors(&self, mut dir: u32, into: &mut Vec<u32>) {
        into.clear();
        while dir != EMPTY {
            let record = &self.dirs[dir as usize];
            into.push(record.name);
            dir = record.parent;
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.dirs.len()
    }

    pub(crate) fn record(&self, dir: u32) -> (u32, u32) {
        let dir = &self.dirs[dir as usize];
        (dir.name, dir.parent)
    }

    pub(crate) fn bytes(&self, allocated: bool) -> usize {
        let count = |len, capacity| if allocated { capacity } else { len };
        let extra = self
            .extra
            .values()
            .map(|spans| count(spans.len(), spans.capacity()) * std::mem::size_of::<(u32, u32)>())
            .sum::<usize>()
            + count(self.extra.len(), self.extra.capacity())
                * std::mem::size_of::<(u32, Vec<(u32, u32)>)>();
        count(self.dirs.len(), self.dirs.capacity()) * std::mem::size_of::<Directory>()
            + count(self.bits.len(), self.bits.capacity()) * std::mem::size_of::<u64>()
            + self.lookup.capacity() * std::mem::size_of::<u32>()
            + extra
    }
}

// Counts the bytes from_utf8_lossy would produce without allocating its replacement string.
pub(crate) fn display_len(mut bytes: &[u8]) -> usize {
    let mut len = 0;
    loop {
        match std::str::from_utf8(bytes) {
            Ok(valid) => return len + valid.len(),
            Err(error) => {
                len += error.valid_up_to() + char::REPLACEMENT_CHARACTER.len_utf8();
                let Some(invalid) = error.error_len() else {
                    return len;
                };
                bytes = &bytes[error.valid_up_to() + invalid..];
            }
        }
    }
}

#[cfg(test)]
#[path = "searchblocks_tests.rs"]
mod tests;
