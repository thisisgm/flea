//! Immutable arena-backed string maps: one UTF-8 buffer with deduplicated values and open-addressed u32 slots.
use foldhash::quality::RandomState;
use std::alloc::Layout;
use std::collections::HashMap;
use std::hash::BuildHasher;

const EMPTY: u32 = u32::MAX;
type OwnedPair = (Box<str>, Box<str>);

#[derive(Clone, Copy)]
struct Entry {
    key_off: u32,
    key_len: u16,
    val_off: u32,
    val_len: u16,
}

#[derive(Default)]
pub struct ArenaBuilder {
    buf: String,
    interned: HashMap<String, u32, RandomState>,
}

impl ArenaBuilder {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            interned: HashMap::with_hasher(RandomState::default()),
        }
    }

    fn intern(&mut self, text: &str, len: u16) -> Option<u32> {
        if let Some(&off) = self.interned.get(text) {
            return Some(off);
        }
        let off = span_offset(self.buf.len(), len)?;
        self.buf.push_str(text);
        self.interned.insert(text.to_owned(), off);
        Some(off)
    }

    fn entry(&mut self, key: &str, value: &str) -> Option<Entry> {
        let key_len = u16::try_from(key.len()).ok()?;
        let val_len = u16::try_from(value.len()).ok()?;
        let key_off = self.intern(key, key_len)?;
        let val_off = self.intern(value, val_len)?;
        Some(Entry {
            key_off,
            key_len,
            val_off,
            val_len,
        })
    }

    /// Builds a table in this arena. The last value for each key wins.
    pub fn table<'a>(&mut self, pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> SubMap {
        let mut unique = HashMap::with_hasher(RandomState::default());
        unique.extend(pairs);

        let mut entries = Vec::new();
        let mut overflow = Vec::new();
        let mut cap = 0;
        for (key, value) in unique {
            if let Some(next_cap) = entries.len().checked_add(1).and_then(slot_capacity)
                && let Some(entry) = self.entry(key, value)
            {
                entries.push(entry);
                cap = next_cap;
            } else {
                overflow.push((Box::<str>::from(key), Box::<str>::from(value)));
            }
        }
        overflow.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        let hash = RandomState::default();
        SubMap {
            slots: build_slots(&self.buf, &entries, cap, &hash),
            entries: entries.into_boxed_slice(),
            overflow: overflow.into_boxed_slice(),
            hash,
        }
    }

    pub fn finish(self) -> Box<str> {
        self.buf.into_boxed_str()
    }
}

fn span_offset(offset: usize, len: u16) -> Option<u32> {
    let offset = u32::try_from(offset).ok()?;
    let end = offset.checked_add(u32::from(len))?;
    // String and Vec allocations must also fit in isize on 32-bit targets.
    isize::try_from(end).ok()?;
    Some(offset)
}

fn slot_capacity(count: usize) -> Option<usize> {
    let entries = u32::try_from(count).ok()?;
    // This also bounds every entry index below the EMPTY sentinel.
    let min_slots = (entries.checked_mul(4)? / 3).checked_add(2)?;
    let cap = usize::try_from(min_slots.max(8).checked_next_power_of_two()?).ok()?;
    Layout::array::<Entry>(count).ok()?;
    Layout::array::<u32>(cap).ok()?;
    Some(cap)
}

fn build_slots(arena: &str, entries: &[Entry], cap: usize, hash: &RandomState) -> Box<[u32]> {
    let mut slots = vec![EMPTY; cap].into_boxed_slice();
    debug_assert!(entries.len() < EMPTY as usize);
    for (idx, entry) in (0..EMPTY).zip(entries) {
        let mask = cap - 1;
        let start = entry.key_off as usize;
        let key = &arena[start..start + usize::from(entry.key_len)];
        let mut at = hash.hash_one(key) as usize & mask;
        while slots[at] != EMPTY {
            at = (at + 1) & mask;
        }
        slots[at] = idx;
    }
    slots
}

pub struct SubMap {
    entries: Box<[Entry]>,
    slots: Box<[u32]>,
    // Sorted by key for lookup when a pair exceeds the packed representation.
    overflow: Box<[OwnedPair]>,
    hash: RandomState,
}

impl SubMap {
    #[inline]
    pub fn get<'a>(&'a self, arena: &'a str, key: &str) -> Option<&'a str> {
        self.get_packed(arena, key).or_else(|| {
            let idx = self
                .overflow
                .binary_search_by(|(k, _)| k.as_ref().cmp(key))
                .ok()?;
            Some(self.overflow[idx].1.as_ref())
        })
    }

    #[inline]
    fn get_packed<'a>(&self, arena: &'a str, key: &str) -> Option<&'a str> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut at = self.hash.hash_one(key) as usize & mask;
        let klen = key.len();
        loop {
            let idx = self.slots[at];
            if idx == EMPTY {
                return None;
            }
            let entry = self.entries[idx as usize];
            if entry.key_len as usize == klen {
                let start = entry.key_off as usize;
                if &arena[start..start + klen] == key {
                    let vstart = entry.val_off as usize;
                    return Some(&arena[vstart..vstart + entry.val_len as usize]);
                }
            }
            at = (at + 1) & mask;
        }
    }
}

pub struct PackedMap {
    arena: Box<str>,
    map: SubMap,
}

impl PackedMap {
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut builder = ArenaBuilder::new();
        let map = builder.table(pairs);
        Self {
            arena: builder.finish(),
            map,
        }
    }

    #[inline]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(&self.arena, key)
    }
}

#[cfg(test)]
#[path = "packedmap_tests.rs"]
mod tests;
