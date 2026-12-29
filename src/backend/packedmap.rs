//! Immutable arena-backed string maps: one UTF-8 buffer with deduplicated values and open-addressed u32 slots.
use foldhash::fast::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;

const EMPTY: u32 = u32::MAX;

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
    interned: HashMap<String, (u32, u16), RandomState>,
}

impl ArenaBuilder {
    pub fn new() -> Self {
        Self {
            buf: String::new(),
            interned: HashMap::with_hasher(RandomState::default()),
        }
    }

    fn intern(&mut self, text: &str) -> (u32, u16) {
        if let Some(&span) = self.interned.get(text) {
            return span;
        }
        let off = self.buf.len() as u32;
        let len = text.len() as u16;
        self.buf.push_str(text);
        self.interned.insert(text.to_owned(), (off, len));
        (off, len)
    }

    pub fn table<'a>(
        &mut self,
        pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> SubMap {
        let mut entries = Vec::new();
        for (k, v) in pairs {
            if k.len() > usize::from(u16::MAX) || v.len() > usize::from(u16::MAX) {
                continue;
            }
            let (key_off, key_len) = self.intern(k);
            let (val_off, val_len) = self.intern(v);
            entries.push(Entry {
                key_off,
                key_len,
                val_off,
                val_len,
            });
        }
        if entries.is_empty() {
            return SubMap::empty();
        }
        let hash = RandomState::default();
        let cap = (entries.len() * 4 / 3 + 2).max(8).next_power_of_two();
        let mask = cap - 1;
        let mut slots = vec![EMPTY; cap];
        for (idx, entry) in entries.iter().enumerate() {
            let key = &self.buf[entry.key_off as usize..entry.key_off as usize + entry.key_len as usize];
            let mut at = hash.hash_one(key) as usize & mask;
            while slots[at] != EMPTY {
                at = (at + 1) & mask;
            }
            slots[at] = idx as u32;
        }
        SubMap {
            entries: entries.into_boxed_slice(),
            slots: slots.into_boxed_slice(),
            hash,
        }
    }

    pub fn finish(self) -> Box<str> {
        self.buf.into_boxed_str()
    }
}

pub struct SubMap {
    entries: Box<[Entry]>,
    slots: Box<[u32]>,
    hash: RandomState,
}

impl SubMap {
    fn empty() -> Self {
        Self {
            entries: Box::new([]),
            slots: Box::new([]),
            hash: RandomState::default(),
        }
    }

    #[inline]
    pub fn get<'a>(&self, arena: &'a str, key: &str) -> Option<&'a str> {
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
