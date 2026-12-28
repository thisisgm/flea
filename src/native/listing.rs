//! One directory's rows: names in a single arena, fixed-size records beside it, sorted in place.
//! A 100,000-file folder is two allocations rather than one per file.
use super::kinds::Kind;
use super::platform::{Os, Platform};
use crate::json::write_escaped;
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

const DIR: u8 = 1;
const VOLUME: u8 = 2;

#[derive(Clone, Copy)]
struct Row {
    at: u32,
    len: u32,
    size: u64,
    mtime: i64,
    flags: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortBy {
    Name,
    Size,
    Mtime,
    Kind,
}

impl SortBy {
    pub fn parse(text: &str) -> Self {
        match text {
            "size" => Self::Size,
            "mtime" | "modified" | "date" => Self::Mtime,
            "kind" | "type" | "ext" => Self::Kind,
            _ => Self::Name,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Order {
    pub by: SortBy,
    pub desc: bool,
    pub dirs_first: bool,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            by: SortBy::Name,
            desc: false,
            dirs_first: true,
        }
    }
}

#[derive(Default)]
pub struct Listing {
    names: String,
    rows: Vec<Row>,
    /// The order `rows` currently stands in, so a repeat sort is free and a flip reverses in place.
    sorted: Option<Order>,
}

impl Listing {
    pub fn volumes() -> Self {
        let mut listing = Self::default();
        for name in Os::volumes() {
            listing.push(&name, true, 0, 0);
            listing.rows.last_mut().expect("just pushed").flags |= VOLUME;
        }
        listing
    }

    /// `dir` is None at the virtual root, whose rows are the volumes.
    pub fn read(dir: Option<&Path>, hidden: bool) -> io::Result<Self> {
        Self::read_with(dir, hidden, &mut Default::default())
    }

    /// Reads `dir` using a caller-owned enumeration buffer so repeated reads reuse one allocation.
    pub fn read_with(
        dir: Option<&Path>,
        hidden: bool,
        buffer: &mut <Os as Platform>::Buffer,
    ) -> io::Result<Self> {
        let Some(dir) = dir else {
            return Ok(Self::volumes());
        };
        let mut listing = Self::default();
        Os::read_dir(dir, buffer, |entry| {
            if hidden || !entry.hidden {
                let size = if entry.kind.is_dir() { 0 } else { entry.size };
                listing.push(&entry.text(), entry.kind.is_dir(), size, entry.mtime);
            }
            // Row offsets are 32-bit; a directory past 4 GiB of names stops there rather than wrapping.
            listing.names.len() < (u32::MAX as usize) - 0x2_0000
        })?;
        Ok(listing)
    }

    pub fn push(&mut self, name: &str, dir: bool, size: u64, mtime: i64) {
        self.sorted = None;
        self.rows.push(Row {
            at: self.names.len() as u32,
            len: name.len() as u32,
            size,
            mtime,
            flags: if dir { DIR } else { 0 },
        });
        self.names.push_str(name);
    }

    pub fn with_capacity(rows: usize, name_bytes: usize) -> Self {
        Self {
            names: String::with_capacity(name_bytes),
            rows: Vec::with_capacity(rows),
            sorted: None,
        }
    }

    pub fn clear(&mut self) {
        self.names.clear();
        self.rows.clear();
        self.sorted = None;
    }

    /// Moves every row of `other` onto the end in one copy, keeping `other`'s buffers for reuse.
    pub fn append(&mut self, other: &mut Self) {
        if other.rows.is_empty() {
            return;
        }
        let shift = self.names.len() as u32;
        self.names.push_str(&other.names);
        self.rows.reserve(other.rows.len());
        self.rows.extend(other.rows.iter().map(|row| Row {
            at: row.at + shift,
            ..*row
        }));
        self.sorted = None;
        other.clear();
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    fn name_of(&self, row: &Row) -> &str {
        &self.names[row.at as usize..(row.at + row.len) as usize]
    }

    pub fn name(&self, at: usize) -> Option<&str> {
        self.rows.get(at).map(|row| self.name_of(row))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(|row| self.name_of(row))
    }

    pub fn is_dir(&self, at: usize) -> bool {
        self.rows.get(at).is_some_and(|row| row.flags & DIR != 0)
    }

    pub fn size(&self, at: usize) -> u64 {
        self.rows.get(at).map_or(0, |row| row.size)
    }

    pub fn mtime(&self, at: usize) -> i64 {
        self.rows.get(at).map_or(0, |row| row.mtime)
    }

    /// `row` of `from`, under a name of its own.
    pub fn push_from(&mut self, from: &Self, at: usize, name: &str) {
        let row = from.rows[at];
        self.push(name, row.flags & DIR != 0, row.size, row.mtime);
        self.rows.last_mut().expect("just pushed").flags = row.flags;
    }

    fn kind(&self, row: &Row) -> Kind {
        if row.flags & VOLUME != 0 {
            return Kind::DRIVE;
        }
        // A search row is a relative path; only its last part has an extension.
        Kind::of(self.name_of(row), row.flags & DIR != 0)
    }

    /// Most comparisons end on the keys beside each index, without touching the arena.
    pub fn sort(&mut self, order: Order) {
        if self.rows.len() <= 1 || self.sorted == Some(order) {
            self.sorted = Some(order);
            return;
        }
        // Flipping ascending <-> descending on an already-sorted listing reverses each group in place.
        if self.sorted
            == Some(Order {
                desc: !order.desc,
                ..order
            })
        {
            if order.dirs_first {
                let split = self.rows.partition_point(|row| row.flags & DIR != 0);
                self.rows[..split].reverse();
                self.rows[split..].reverse();
            } else {
                self.rows.reverse();
            }
            self.sorted = Some(order);
            return;
        }

        // Every sort order uses compact 16-byte `(u64, u32)` keys (4 per cache line) and pure integer sorting,
        // refining only actual tie-runs so a single outlier filename never degrades a 20k-file folder.
        let shared = if order.by == SortBy::Name {
            self.shared_start()
        } else {
            0
        };
        let mut keys: Vec<(u64, u32)> = Vec::with_capacity(self.rows.len());
        let mut groups = [0..0, 0..0];
        for (group, dirs) in [(0, true), (1, false)] {
            let start = keys.len();
            for (at, row) in self.rows.iter().enumerate() {
                if !order.dirs_first && group == 1 {
                    break;
                }
                if !order.dirs_first || (row.flags & DIR != 0) == dirs {
                    keys.push((self.primary_key(row, order.by, shared), at as u32));
                }
            }
            groups[group] = start..keys.len();
        }
        let tie_offset = if order.by == SortBy::Name {
            shared + 8
        } else {
            0
        };
        for group in groups {
            let slice = &mut keys[group];
            slice.sort_unstable_by_key(|&(key, _)| key);
            let mut i = 0;
            while i < slice.len() {
                let key = slice[i].0;
                let mut j = i + 1;
                while j < slice.len() && slice[j].0 == key {
                    j += 1;
                }
                if j - i > 1 {
                    self.refine_ties(&mut slice[i..j], tie_offset);
                }
                i = j;
            }
            if order.desc {
                slice.reverse();
            }
        }
        self.rows = keys.iter().map(|&(_, at)| self.rows[at as usize]).collect();
        self.sorted = Some(order);
    }

    /// Recursively resolves equal-key runs using 8-byte pure-integer chunks before touching `by_name`.
    fn refine_ties(&self, slice: &mut [(u64, u32)], offset: usize) {
        if slice.len() <= 8 {
            slice.sort_unstable_by(|a, b| {
                let (ra, rb) = (&self.rows[a.1 as usize], &self.rows[b.1 as usize]);
                by_name(self.name_of(ra), self.name_of(rb), offset)
            });
            return;
        }
        let mut any_left = false;
        for entry in slice.iter_mut() {
            let tail = self
                .name_of(&self.rows[entry.1 as usize])
                .as_bytes()
                .get(offset..)
                .unwrap_or_default();
            any_left |= !tail.is_empty();
            entry.0 = prefix(tail);
        }
        if !any_left {
            slice.sort_unstable_by(|a, b| {
                let (ra, rb) = (&self.rows[a.1 as usize], &self.rows[b.1 as usize]);
                self.name_of(ra).cmp(self.name_of(rb))
            });
            return;
        }
        slice.sort_unstable_by_key(|&(key, _)| key);
        let mut i = 0;
        while i < slice.len() {
            let key = slice[i].0;
            let mut j = i + 1;
            while j < slice.len() && slice[j].0 == key {
                j += 1;
            }
            if j - i > 1 {
                self.refine_ties(&mut slice[i..j], offset + 8);
            }
            i = j;
        }
    }

    /// How many bytes every name starts with alike, case aside. Stops on the first mismatch.
    fn shared_start(&self) -> usize {
        let Some(first) = self.name(0).map(str::as_bytes) else {
            return 0;
        };
        let mut shared = first.len();
        for name in self.names().skip(1) {
            shared = first[..shared]
                .iter()
                .zip(name.as_bytes())
                .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
                .count();
            if shared == 0 {
                return 0;
            }
        }
        shared
    }

    #[inline]
    fn primary_key(&self, row: &Row, by: SortBy, shared: usize) -> u64 {
        match by {
            SortBy::Name => prefix(&self.name_of(row).as_bytes()[shared..]),
            SortBy::Size => row.size,
            SortBy::Mtime => (row.mtime as u64) ^ (1 << 63),
            SortBy::Kind => self.kind(row).rank(),
        }
    }

    /// Appends the `rows` line for a window, straight into `out`.
    pub fn write_rows(&self, out: &mut String, start: usize, count: usize, listing: usize) {
        let end = start.saturating_add(count).min(self.rows.len());
        let window = self.rows.get(start..end).unwrap_or(&[]);
        out.reserve(window.len() * 128 + 256);
        let mut slots = [u8::MAX; Kind::COUNT];
        let mut kinds: Vec<Kind> = Vec::new();
        let drawn: Vec<Kind> = window.iter().map(|row| self.kind(row)).collect();
        for &kind in &drawn {
            if slots[kind.index()] == u8::MAX {
                slots[kind.index()] = kinds.len() as u8;
                kinds.push(kind);
            }
        }
        let _ = write!(
            out,
            r#"{{"t":"rows","start":{start},"listing":{listing},"kinds":["#
        );
        for (at, kind) in kinds.iter().enumerate() {
            let _ = write!(out, r#"{}"{}""#, if at > 0 { "," } else { "" }, kind.text());
        }
        out.push_str(r#"],"rows":["#);
        for (at, (row, kind)) in window.iter().zip(&drawn).enumerate() {
            out.push_str(if at > 0 { r#",{"n":""# } else { r#"{"n":""# });
            write_escaped(out, self.name_of(row));
            let dir = row.flags & DIR != 0;
            let _ = write!(
                out,
                r#"","d":{dir},"s":{},"m":{},"p":{},"i":"{}","k":{},"x":false,"t":false}}"#,
                row.size,
                row.mtime,
                if dir { 0o755 } else { 0o644 },
                kind.icon(),
                slots[kind.index()],
            );
        }
        out.push_str("]}\n");
    }
}

/// The first eight bytes, ASCII-folded, big-endian: ordered exactly as `by_name` orders those bytes.
fn prefix(name: &[u8]) -> u64 {
    let mut head = [0u8; 8];
    let len = name.len().min(8);
    head[..len].copy_from_slice(&name[..len]);
    head.make_ascii_lowercase();
    u64::from_be_bytes(head)
}

/// Past the `shared` bytes both start with alike. ASCII case folds; two spellings of one word keep a fixed order of their own.
fn by_name(a: &str, b: &str, shared: usize) -> Ordering {
    a.as_bytes()
        .get(shared..)
        .unwrap_or_default()
        .iter()
        .map(|b| b.to_ascii_lowercase())
        .cmp(
            b.as_bytes()
                .get(shared..)
                .unwrap_or_default()
                .iter()
                .map(|b| b.to_ascii_lowercase()),
        )
        .then_with(|| a.cmp(b))
}
