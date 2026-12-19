// Directory ancestry and contiguous-span membership for dense, locally mutable blocks.
use super::searchnames::{lookup_len, slot, table, Names, Refusal, Seeded, EMPTY};
use std::collections::HashMap;
use std::hash::BuildHasher;

// Reserve the top three bits of Row::parent_flags for RowFlags and the last parent id for EMPTY.
pub(crate) const MAX_DIR_ID: u32 = (1 << 29) - 2;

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

    #[allow(dead_code)] // The review-fb1-allocation target includes this module directly.
    pub(crate) fn hasher(&self) -> Seeded {
        self.hash.clone()
    }

    pub(crate) fn directory(
        &mut self,
        names: &Names,
        parent: u32,
        name: u32,
    ) -> Result<u32, Refusal> {
        let hash = self.hash.hash_one((parent, name));
        self.directory_hashed(names, parent, name, hash)
    }

    pub(crate) fn directory_hashed(
        &mut self,
        names: &Names,
        parent: u32,
        name: u32,
        hash: u64,
    ) -> Result<u32, Refusal> {
        debug_assert_eq!(hash, self.hash.hash_one((parent, name)));
        if self.lookup.is_empty() && !self.dirs.is_empty() {
            self.rebuild_lookup(self.dirs.len() + 1)?;
        }
        let mut at = if !self.lookup.is_empty() {
            let at = slot(&self.lookup, hash, |id| {
                let dir = &self.dirs[id as usize];
                (dir.parent, dir.name) == (parent, name)
            });
            if self.lookup[at] != EMPTY {
                return Ok(self.lookup[at]);
            }
            Some(at)
        } else {
            None
        };
        let id = u32::try_from(self.dirs.len())
            .ok()
            .filter(|&id| id <= MAX_DIR_ID)
            .ok_or("capacity")?;
        let name_bits = names.bits(name as usize);
        let name_display_len = if name_bits & super::searchbits::UNKNOWN == 0 {
            // The searchbits LUT leaves UNKNOWN clear only for ASCII, whose display and byte lengths match.
            let len = names.byte_len(name);
            debug_assert_eq!(len, display_len(names.get(name)));
            len
        } else {
            display_len(names.get(name))
        };
        let text_len = self
            .text_len(parent)
            .checked_add(u32::from(parent != EMPTY))
            .and_then(|len| len.checked_add(name_display_len as u32))
            .ok_or("capacity")?;
        if (self.dirs.len() + 1) * 4 > self.lookup.len() * 3 {
            self.rebuild_lookup(self.dirs.len() + 1)?;
            at = None;
        }
        self.dirs.try_reserve(1).map_err(|_| "allocation")?;
        self.bits.try_reserve(1).map_err(|_| "allocation")?;
        let at = at.unwrap_or_else(|| slot(&self.lookup, hash, |_| false));
        let sibling = if parent == EMPTY {
            self.child
        } else {
            self.dirs[parent as usize].child
        };
        let bits = name_bits | super::searchbits::mask(b"/") | self.bits(parent);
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

    // The scope has no row; other directory identities live in their containing block.
    pub(crate) fn identity(&self, dir: u32) -> Option<(u32, u32)> {
        if dir == EMPTY {
            return None;
        }
        let dir = &self.dirs[dir as usize];
        Some((dir.parent, dir.name))
    }

    pub(crate) fn try_extend_children(&self, dir: u32, out: &mut Vec<u32>) -> Result<(), Refusal> {
        let head = if dir == EMPTY {
            self.child
        } else {
            self.dirs[dir as usize].child
        };
        let mut count = 0usize;
        let mut child = head;
        while child != EMPTY {
            count += 1;
            child = self.dirs[child as usize].sibling;
        }
        if count == 0 {
            return Ok(());
        }
        out.try_reserve(count).map_err(|_| "allocation")?;
        let mut child = head;
        while child != EMPTY {
            out.push(child);
            child = self.dirs[child as usize].sibling;
        }
        Ok(())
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

#[path = "searchblockspans.rs"]
mod spans;

#[cfg(test)]
#[path = "searchblocks_tests.rs"]
mod tests;
