// Lock-free per-worker staging: filters entries, deduplicates batch names, and precomputes hashes and bitmasks.
use super::Class;
use crate::backend::searchbits::mask;
pub(crate) use crate::backend::searchnames::PreparedName;
use crate::backend::searchnames::{Refusal, Seeded, EMPTY};
use crate::backend::searchread::{Directory, RowFlags};
use std::hash::BuildHasher;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// 4096 u32 slots = 16 KiB per worker, keeping local dedup probes inside L1 cache.
const LOCAL_LOOKUP_LEN: usize = 4096;
const LOCAL_LOOKUP_MASK: usize = LOCAL_LOOKUP_LEN - 1;
const LOCAL_DEDUP_CAP: usize = 2048;
// An empty slot ends every probe, and every slot index fits in u16.
const _: () = assert!(LOCAL_DEDUP_CAP < LOCAL_LOOKUP_LEN && LOCAL_LOOKUP_LEN <= 1 << 16);
const MAX_RETAINED_BYTES: usize = 128 * 1024;
const MAX_RETAINED_ITEMS: usize = 4096;

#[derive(Clone)]
pub(crate) struct WalkSeeds {
    pub(crate) epoch: u64,
    pub(crate) name_hash: Seeded,
    pub(crate) block_hash: Seeded,
}

#[derive(Clone, Copy)]
pub(crate) struct DirHint {
    pub(crate) epoch: u64,
    pub(crate) parent_block: u32,
    pub(crate) name_id: u32,
}

pub(super) struct LocalQueued {
    pub(super) dir: PathBuf,
    pub(super) parent: Option<Class>,
    pub(super) hint: Option<DirHint>,
}

#[derive(Clone, Copy)]
pub(crate) struct PreparedRow {
    pub(crate) local_name: u32,
    pub(crate) flags: RowFlags,
}

pub(super) struct PreparedSubdir {
    pub(super) path: PathBuf,
    pub(super) class: Option<Class>,
    pub(super) local_name: u32,
}

pub(crate) struct PreparedDir {
    pub(crate) rel: PathBuf,
    pub(crate) hint: Option<(DirHint, u64)>,
    pub(crate) name_range: Range<usize>,
    pub(crate) row_range: Range<usize>,
    pub(super) subdirs_range: Range<usize>,
    pub(crate) max_name_len: usize,
    pub(crate) partial: Option<Refusal>,
    pub(crate) watch_failed: bool,
}

pub(crate) struct PreparedBatchView<'a> {
    pub(crate) epoch: u64,
    pub(crate) bytes: &'a [u8],
    pub(crate) names: &'a [PreparedName],
    pub(crate) rows: &'a [PreparedRow],
}

impl PreparedBatchView<'_> {
    #[inline]
    pub(crate) fn name_bytes(&self, name: &PreparedName) -> &[u8] {
        let start = name.off as usize;
        &self.bytes[start..start + name.len as usize]
    }
}

pub(super) struct PrepBatch {
    seeds: WalkSeeds,
    bytes: Vec<u8>,
    names: Vec<PreparedName>,
    lookup: Vec<u32>,
    touched: Vec<u16>,
    rows: Vec<PreparedRow>,
    subdirs: Vec<PreparedSubdir>,
    dirs: Vec<PreparedDir>,
    resolved: Vec<u32>,
}

impl PrepBatch {
    pub(super) fn new(seeds: WalkSeeds) -> Self {
        Self {
            seeds,
            bytes: Vec::new(),
            names: Vec::new(),
            lookup: Vec::new(),
            touched: Vec::new(),
            rows: Vec::new(),
            subdirs: Vec::new(),
            dirs: Vec::new(),
            resolved: Vec::new(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    pub(super) fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn push_directory(
        &mut self,
        dir: &Path,
        rel: PathBuf,
        read: &Directory,
        hidden: bool,
        class: Class,
        hint: Option<DirHint>,
    ) {
        let hint = hint.map(|h| {
            (
                h,
                self.seeds.block_hash.hash_one((h.parent_block, h.name_id)),
            )
        });
        let name_start = self.names.len();
        let row_start = self.rows.len();
        let subdirs_start = self.subdirs.len();
        let mut max_name_len = 0usize;
        let use_dedup = !(self.dirs.is_empty() && read.len() >= LOCAL_DEDUP_CAP);
        if use_dedup && self.lookup.is_empty() {
            self.lookup.resize(LOCAL_LOOKUP_LEN, EMPTY);
        }
        for (os_name, flags) in read.visible_entries(hidden) {
            let bytes = os_name.as_bytes();
            let hash = self.seeds.name_hash.hash_one(bytes);
            let local_name = self.intern_local(bytes, hash, use_dedup);
            self.rows.push(PreparedRow { local_name, flags });
            max_name_len = max_name_len.max(bytes.len());
            // A symlink reports its own type, so a link to a directory is never descended.
            if flags.is_dir() {
                self.subdirs.push(PreparedSubdir {
                    path: dir.join(os_name),
                    class: Some(class.clone()),
                    local_name,
                });
            }
        }
        self.dirs.push(PreparedDir {
            rel,
            hint,
            name_range: name_start..self.names.len(),
            row_range: row_start..self.rows.len(),
            subdirs_range: subdirs_start..self.subdirs.len(),
            max_name_len,
            partial: read.partial,
            watch_failed: read.watch_failed,
        });
    }

    fn intern_local(&mut self, bytes: &[u8], hash: u64, use_dedup: bool) -> u32 {
        if use_dedup {
            let mut at = hash as usize & LOCAL_LOOKUP_MASK;
            loop {
                let id = self.lookup[at];
                if id == EMPTY {
                    break;
                }
                let existing = &self.names[id as usize];
                if existing.hash == hash
                    && existing.len as usize == bytes.len()
                    && &self.bytes[existing.off as usize..existing.off as usize + bytes.len()]
                        == bytes
                {
                    return id;
                }
                at = (at + 1) & LOCAL_LOOKUP_MASK;
            }
            let id = self.push_local_name(bytes, hash);
            if self.touched.len() < LOCAL_DEDUP_CAP {
                self.lookup[at] = id;
                self.touched.push(at as u16);
            }
            return id;
        }
        self.push_local_name(bytes, hash)
    }

    fn push_local_name(&mut self, bytes: &[u8], hash: u64) -> u32 {
        let id = self.names.len() as u32;
        let off = self.bytes.len() as u32;
        let bits = mask(bytes);
        self.bytes.extend_from_slice(bytes);
        self.names.push(PreparedName {
            off,
            len: bytes.len() as u32,
            hash,
            bits,
        });
        id
    }

    pub(super) fn publish_parts(
        &mut self,
    ) -> (
        PreparedBatchView<'_>,
        &[PreparedDir],
        &mut [PreparedSubdir],
        &mut [u32],
    ) {
        self.resolved.clear();
        self.resolved.resize(self.names.len(), EMPTY);
        (
            PreparedBatchView {
                epoch: self.seeds.epoch,
                bytes: &self.bytes,
                names: &self.names,
                rows: &self.rows,
            },
            &self.dirs,
            &mut self.subdirs,
            &mut self.resolved,
        )
    }

    pub(super) fn clear(&mut self) {
        for &slot in &self.touched {
            self.lookup[slot as usize] = EMPTY;
        }
        self.touched.clear();
        self.dirs.clear();
        self.rows.clear();
        self.subdirs.clear();
        self.names.clear();
        self.bytes.clear();
        self.resolved.clear();
        if self.bytes.capacity() > MAX_RETAINED_BYTES {
            self.bytes = Vec::new();
        }
        if self.names.capacity() > MAX_RETAINED_ITEMS {
            self.names = Vec::new();
        }
        if self.rows.capacity() > MAX_RETAINED_ITEMS {
            self.rows = Vec::new();
        }
        if self.subdirs.capacity() > MAX_RETAINED_ITEMS {
            self.subdirs = Vec::new();
        }
        if self.dirs.capacity() > MAX_RETAINED_ITEMS {
            self.dirs = Vec::new();
        }
        if self.resolved.capacity() > MAX_RETAINED_ITEMS {
            self.resolved = Vec::new();
        }
    }
}

#[cfg(test)]
#[path = "searchwalk_prep_tests.rs"]
mod tests;
