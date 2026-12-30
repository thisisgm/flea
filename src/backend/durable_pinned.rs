// Bounded pinned-directory tracking for durable held-folder transfers and merges.
use super::devs::{dir_id_fails, note_peak_open};
use super::{fsync_dir, seam_flush, HELD_CAP};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

// `/proc/self/fd/<n>` is a kernel magic symlink to an already-pinned directory, so open with O_DIRECTORY only.
fn open_pinned_fd(path: &Path) -> io::Result<File> {
    note_peak_open();
    let file = OpenOptions::new().read(true).custom_flags(crate::oflags::O_DIRECTORY).open(path)?;
    note_peak_open();
    Ok(file)
}

pub(super) fn fsync_dir_open(file: &File) -> io::Result<()> {
    if dir_id_fails(file) {
        return Err(io::Error::other("simulated dir fsync failure"));
    }
    #[cfg(test)]
    super::test_log("dir");
    file.sync_all()
}

pub(crate) fn fsync_dir_file(file: &File) -> io::Result<()> {
    if seam_flush(true) {
        return Err(io::Error::other("simulated fsync failure"));
    }
    fsync_dir_open(file)
}

struct Entry {
    dir: File,
    named: Vec<PathBuf>,
    depth: usize,
}

impl Entry {
    fn new(dir: File, named: &Path) -> Self {
        Self { dir, named: vec![named.to_path_buf()], depth: named.components().count() }
    }

    fn add_named(&mut self, named: &Path) {
        if !self.named.iter().any(|existing| existing == named) {
            self.depth = self.depth.max(named.components().count());
            self.named.push(named.to_path_buf());
        }
    }
}

struct DeferredDir {
    named: Vec<PathBuf>,
    depth: usize,
}

impl DeferredDir {
    fn add_named(&mut self, named: &Path) {
        if !self.named.iter().any(|existing| existing == named) {
            self.depth = self.depth.max(named.components().count());
            self.named.push(named.to_path_buf());
        }
    }
}

fn sync_deferred(key: (u64, u64), def: &DeferredDir) -> io::Result<()> {
    let Some(path) = def.named.first() else { return Ok(()) };
    let file = match crate::backend::opsreq::destdir::resolve_held_dir(path)
        .map_err(crate::backend::opsreq::destdir::WalkError::into_io)?
    {
        crate::backend::opsreq::destdir::HeldTarget::Pinned { dir, .. } => dir,
        crate::backend::opsreq::destdir::HeldTarget::Direct(p) => crate::backend::copyfile::deep::open_long(p)?,
    };
    let meta = file.metadata()?;
    if (meta.dev(), meta.ino()) != key {
        return Err(io::Error::other("pinned directory changed"));
    }
    fsync_dir_file(&file)
}

enum Work {
    Touched(PathBuf),
    Source(PathBuf),
    Pinned((u64, u64)),
    Deferred((u64, u64)),
}

enum EvictItem {
    Pinned(Entry),
    Touched(PathBuf),
    Deferred((u64, u64), DeferredDir),
}

#[derive(Default)]
pub(super) struct PinnedDirs {
    entries: HashMap<(u64, u64), Entry>,
    deferred: HashMap<(u64, u64), DeferredDir>,
    source_touched: HashSet<PathBuf>,
    // Exact named directories whose open or sync failed; O(1) dedup and never erased by a parent sync.
    failed: HashSet<PathBuf>,
    // Sticky across ordinary flushes and cap evictions so final finish never reports ok=true after an earlier failure.
    any_failed: bool,
    deferred_failed: bool,
}

impl PinnedDirs {
    pub(super) fn has_pending(&self) -> bool {
        !self.entries.is_empty()
            || !self.deferred.is_empty()
            || !self.source_touched.is_empty()
            || !self.failed.is_empty()
            || self.any_failed
            || self.deferred_failed
    }

    pub(super) fn note_deferred_sync_failed(&mut self) {
        self.deferred_failed = true;
        self.any_failed = true;
    }

    pub(super) fn deferred_failed(&self) -> bool {
        self.deferred_failed
    }

    pub(super) fn touch_source(&mut self, dir: &Path) {
        self.source_touched.insert(dir.to_path_buf());
    }

    pub(super) fn touch_path(&mut self, pinned_dir: &Path, named_dir: &Path, touched: &mut HashSet<PathBuf>) {
        if let Ok(meta) = pinned_dir.metadata() {
            let key = (meta.dev(), meta.ino());
            if self.add_existing(key, named_dir) {
                return;
            }
        }
        if self.entries.len() >= HELD_CAP {
            self.reserve_slot(touched, named_dir);
        }
        match open_pinned_fd(pinned_dir) {
            Ok(file) => self.insert_open(file, named_dir),
            Err(_) => self.record_failed(named_dir),
        }
    }

    pub(super) fn touch_file(&mut self, dir: &File, named_dir: &Path, touched: &mut HashSet<PathBuf>) {
        if let Ok(meta) = dir.metadata() {
            let key = (meta.dev(), meta.ino());
            if self.add_existing(key, named_dir) {
                return;
            }
            if self.entries.len() >= HELD_CAP {
                self.reserve_slot(touched, named_dir);
            }
            if let Ok(cloned) = dir.try_clone() {
                note_peak_open();
                self.entries.insert(key, Entry::new(cloned, named_dir));
                return;
            }
        }
        self.record_failed(named_dir);
    }

    fn add_existing(&mut self, key: (u64, u64), named_dir: &Path) -> bool {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.add_named(named_dir);
            return true;
        }
        if let Some(def) = self.deferred.get_mut(&key) {
            def.add_named(named_dir);
            return true;
        }
        false
    }

    fn insert_open(&mut self, file: File, named_dir: &Path) {
        let Ok(meta) = file.metadata() else {
            self.record_failed(named_dir);
            return;
        };
        let key = (meta.dev(), meta.ino());
        if !self.add_existing(key, named_dir) {
            self.entries.insert(key, Entry::new(file, named_dir));
        }
    }

    fn record_failed(&mut self, named_dir: &Path) {
        self.any_failed = true;
        self.failed.insert(named_dir.to_path_buf());
    }

    fn record_failed_all(&mut self, named: &[PathBuf]) {
        self.any_failed = true;
        for path in named {
            self.failed.insert(path.clone());
        }
    }

    fn demote_shallowest(&mut self) {
        let Some(key) = self.entries.iter().min_by_key(|(_, e)| e.depth).map(|(&k, _)| k) else {
            return;
        };
        if let Some(entry) = self.entries.remove(&key) {
            self.deferred.insert(key, DeferredDir { named: entry.named, depth: entry.depth });
        }
    }

    // Frees capacity BEFORE opening the next descriptor while keeping ancestors of `incoming` un-flushed.
    fn reserve_slot(&mut self, touched: &mut HashSet<PathBuf>, incoming: &Path) {
        let mut retained = HashMap::new();
        let mut evict: Vec<((u64, u64), Entry)> = Vec::new();
        for (key, entry) in self.entries.drain() {
            if entry.named.iter().any(|p| incoming.starts_with(p)) {
                retained.insert(key, entry);
            } else {
                evict.push((key, entry));
            }
        }
        self.entries = retained;
        if evict.is_empty() {
            self.demote_shallowest();
            return;
        }
        let keep_ancestor = |p: &Path| {
            incoming.starts_with(p) || self.entries.values().any(|e| e.named.iter().any(|r| r.starts_with(p)))
        };
        let mut pulled_touched: Vec<PathBuf> = touched.iter().filter(|p| !keep_ancestor(p)).cloned().collect();
        let mut pulled_deferred: Vec<((u64, u64), DeferredDir)> = Vec::new();
        let deferred_keys: Vec<(u64, u64)> = self
            .deferred
            .iter()
            .filter(|(_, d)| !d.named.iter().any(|p| keep_ancestor(p)))
            .map(|(&k, _)| k)
            .collect();
        for key in deferred_keys {
            if let Some(def) = self.deferred.remove(&key) {
                pulled_deferred.push((key, def));
            }
        }
        if !pulled_touched.is_empty() || !pulled_deferred.is_empty() {
            evict.sort_by_key(|(_, e)| e.depth);
            while self.entries.len() + evict.len() > HELD_CAP.saturating_sub(2) && !evict.is_empty() {
                let (key, entry) = evict.remove(0);
                pulled_deferred.push((key, DeferredDir { named: entry.named, depth: entry.depth }));
            }
        }
        let mut work: Vec<(usize, EvictItem)> = Vec::with_capacity(evict.len() + pulled_touched.len() + pulled_deferred.len());
        work.extend(evict.into_iter().map(|(_, entry)| (entry.depth, EvictItem::Pinned(entry))));
        work.extend(pulled_touched.drain(..).map(|dir| (dir.components().count(), EvictItem::Touched(dir))));
        work.extend(pulled_deferred.into_iter().map(|(key, def)| (def.depth, EvictItem::Deferred(key, def))));
        work.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, item) in work {
            match item {
                EvictItem::Pinned(entry) => if fsync_dir_file(&entry.dir).is_err() { self.record_failed_all(&entry.named); },
                EvictItem::Touched(dir) => match fsync_dir(&dir) {
                    Ok(()) => { touched.remove(&dir); }
                    Err(_) => self.record_failed(&dir),
                },
                EvictItem::Deferred(key, def) => if sync_deferred(key, &def).is_err() { self.record_failed_all(&def.named); },
            }
        }
    }

    // Retires an exact emptied source directory after rmdir and queues its surviving parent without clearing failures.
    pub(super) fn retire_removed_dir(&mut self, path: &Path, touched: &mut HashSet<PathBuf>) {
        touched.remove(path);
        self.source_touched.remove(path);
        retain_named(&mut self.entries, |e| &mut e.named, |e, d| e.depth = d, |p| p != path);
        retain_named(&mut self.deferred, |d| &mut d.named, |d, depth| d.depth = depth, |p| p != path);
        if let Some(parent) = path.parent() {
            self.source_touched.insert(parent.to_path_buf());
        }
    }

    // Called only when a cancelled or taken-back copy deleted `root` from disk.
    pub(super) fn forget_tree(&mut self, root: &Path) {
        let keep = |p: &Path| p != root && !p.starts_with(root);
        retain_named(&mut self.entries, |e| &mut e.named, |e, d| e.depth = d, keep);
        retain_named(&mut self.deferred, |d| &mut d.named, |d, depth| d.depth = depth, keep);
        self.source_touched.retain(|p| keep(p));
        self.failed.retain(|p| keep(p));
    }

    pub(super) fn clear_fds(&mut self) {
        self.entries.clear();
    }

    // Flushes matching touched and pinned directories deepest-first, retiring confirmed exact entries and persisting errors.
    pub(super) fn flush_matching(
        &mut self,
        touched: &mut HashSet<PathBuf>,
        dsts: Option<&[PathBuf]>,
    ) -> io::Result<()> {
        let matches = |dir: &Path| match dsts {
            Some(list) => list.iter().any(|dst| dir.starts_with(dst) || Some(dir) == dst.parent()),
            None => true,
        };
        let mut first: Option<io::Error> = None;
        let has_failed = match dsts {
            Some(_) => !self.failed.is_empty() && self.failed.iter().any(|dir| matches(dir)),
            None => self.any_failed || self.deferred_failed || !self.failed.is_empty(),
        };
        if has_failed {
            first = Some(io::Error::other("pinned directory unconfirmed"));
        }
        if !touched.is_empty() || (dsts.is_none() && !self.source_touched.is_empty()) || !self.deferred.is_empty() {
            while self.entries.len() > HELD_CAP.saturating_sub(2) {
                self.demote_shallowest();
            }
        }
        let mut work: Vec<(usize, Work)> = Vec::new();
        for dir in touched.iter().filter(|d| matches(d)) {
            work.push((dir.components().count(), Work::Touched(dir.clone())));
        }
        if dsts.is_none() {
            for dir in &self.source_touched {
                work.push((dir.components().count(), Work::Source(dir.clone())));
            }
        }
        for (&key, entry) in &self.entries {
            if entry.named.iter().any(|path| matches(path)) {
                work.push((entry.depth, Work::Pinned(key)));
            }
        }
        for (&key, def) in &self.deferred {
            if def.named.iter().any(|path| matches(path)) {
                work.push((def.depth, Work::Deferred(key)));
            }
        }
        work.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, item) in work {
            match item {
                Work::Touched(dir) => match fsync_dir(&dir) {
                    Ok(()) => { if dsts.is_some() { touched.remove(&dir); } }
                    Err(e) => { self.record_failed(&dir); first.get_or_insert(e); }
                },
                Work::Source(dir) => match fsync_dir(&dir) {
                    Ok(()) => { self.source_touched.remove(&dir); }
                    Err(e) => { self.record_failed(&dir); first.get_or_insert(e); }
                },
                Work::Pinned(key) => if let Some(entry) = self.entries.get(&key) {
                    match fsync_dir_file(&entry.dir) {
                        Ok(()) => { self.entries.remove(&key); }
                        Err(e) => { let named = entry.named.clone(); self.record_failed_all(&named); first.get_or_insert(e); }
                    }
                },
                Work::Deferred(key) => if let Some(def) = self.deferred.get(&key) {
                    match sync_deferred(key, def) {
                        Ok(()) => { self.deferred.remove(&key); }
                        Err(e) => { let named = def.named.clone(); self.record_failed_all(&named); first.get_or_insert(e); }
                    }
                },
            }
        }
        first.map_or(Ok(()), Err)
    }

    #[cfg(test)]
    pub(super) fn source_touched_len(&self) -> usize {
        self.source_touched.len()
    }
}

fn retain_named<T>(
    map: &mut HashMap<(u64, u64), T>,
    names: impl Fn(&mut T) -> &mut Vec<PathBuf>,
    set_depth: impl Fn(&mut T, usize),
    keep: impl Fn(&Path) -> bool,
) {
    map.retain(|_, value| {
        let list = names(value);
        list.retain(|p| keep(p));
        let depth = list.iter().map(|p| p.components().count()).max().unwrap_or(0);
        let non_empty = !list.is_empty();
        set_depth(value, depth);
        non_empty
    });
}

#[cfg(test)]
#[path = "durable_r4_tests.rs"]
mod r4_tests;
