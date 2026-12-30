// Bounded pinned-directory tracking for durable held-folder transfers and merges.
use super::devs::{fsync_dir_file, note_peak_open, open_pinned_fd, sync_deferred_path};
use super::{fsync_dir, HELD_CAP};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[path = "durable_pathidx.rs"]
mod pathidx;
pub(super) use pathidx::PathSet;
#[cfg(test)]
pub(crate) use pathidx::{test_reset_path_comparisons, test_take_path_comparisons};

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
    fn add_named(&mut self, named: &Path) -> bool {
        if !self.named.iter().any(|existing| existing == named) {
            self.depth = self.depth.max(named.components().count());
            self.named.push(named.to_path_buf());
            true
        } else {
            false
        }
    }
}

fn sync_deferred(key: (u64, u64), def: &DeferredDir) -> io::Result<()> {
    def.named.first().map_or(Ok(()), |path| sync_deferred_path(key, path))
}

enum Work {
    Touched(PathBuf),
    Source(PathBuf),
    Pinned((u64, u64)),
    Deferred((u64, u64)),
}

#[derive(Default)]
pub(super) struct PinnedDirs {
    entries: HashMap<(u64, u64), Entry>,
    deferred: HashMap<(u64, u64), DeferredDir>,
    deferred_paths: pathidx::PathBag,
    source_touched: PathSet,
    // Exact named directories whose open or sync failed; O(1) dedup and never erased by a parent sync.
    failed: HashSet<PathBuf>,
    // Sticky across ordinary flushes and cap evictions so final finish never reports ok=true after an earlier failure.
    any_failed: bool,
    deferred_error: Option<String>,
}

impl PinnedDirs {
    pub(super) fn has_pending(&self) -> bool {
        !self.entries.is_empty()
            || !self.deferred.is_empty()
            || !self.source_touched.is_empty()
            || !self.failed.is_empty()
            || self.any_failed
            || self.deferred_error.is_some()
    }

    pub(super) fn note_deferred_sync_error(&mut self, error: &io::Error) {
        self.deferred_error
            .get_or_insert_with(|| crate::error::io_message(error));
        self.any_failed = true;
    }

    pub(super) fn deferred_error(&self) -> Option<&str> {
        self.deferred_error.as_deref()
    }

    pub(super) fn touch_source(&mut self, dir: &Path) {
        self.source_touched.insert(dir);
    }

    pub(super) fn touch_path(&mut self, pinned_dir: &Path, named_dir: &Path, touched: &PathSet) {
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

    pub(super) fn touch_file(&mut self, dir: &File, named_dir: &Path, touched: &PathSet) {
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
            self.record_failed(named_dir);
            return;
        }
        self.record_failed(named_dir);
    }

    fn add_existing(&mut self, key: (u64, u64), named_dir: &Path) -> bool {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.add_named(named_dir);
            return true;
        }
        if let Some(def) = self.deferred.get_mut(&key) {
            if def.add_named(named_dir) {
                self.deferred_paths.inc(named_dir);
            }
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

    fn insert_deferred(&mut self, key: (u64, u64), entry: Entry) {
        for path in &entry.named {
            self.deferred_paths.inc(path);
        }
        if let Some(old) = self.deferred.insert(key, DeferredDir { named: entry.named, depth: entry.depth }) {
            for path in &old.named {
                self.deferred_paths.dec(path);
            }
        }
    }

    fn remove_deferred(&mut self, key: (u64, u64)) {
        if let Some(def) = self.deferred.remove(&key) {
            for path in &def.named {
                self.deferred_paths.dec(path);
            }
        }
    }

    fn retain_deferred(&mut self, keep: impl Fn(&Path) -> bool) {
        let paths = &mut self.deferred_paths;
        self.deferred.retain(|_, def| {
            def.named.retain(|p| {
                if keep(p) { true } else { paths.dec(p); false }
            });
            def.depth = def.named.iter().map(|p| p.components().count()).max().unwrap_or(0);
            !def.named.is_empty()
        });
    }

    fn demote_shallowest(&mut self) -> Option<(u64, u64)> {
        let key = self.entries.iter().min_by_key(|(_, e)| e.depth).map(|(&k, _)| k)?;
        let entry = self.entries.remove(&key)?;
        self.insert_deferred(key, entry);
        Some(key)
    }

    // Frees capacity BEFORE opening the next descriptor while keeping ancestors of `incoming` un-flushed.
    // Live non-ancestor victims are synced directly via their open fd (or demoted to `deferred` when a pending
    // descendant exists), never reopening `deferred` or `touched` paths before publication.
    fn reserve_slot(&mut self, touched: &PathSet, incoming: &Path) {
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
        let mut sync_now = Vec::new();
        for (key, entry) in evict {
            let has_pending_descendant = pathidx::count_comparisons(|| {
                entry.named.iter().any(|p| touched.has_prefix(p) || self.deferred_paths.has_prefix(p))
            });
            if has_pending_descendant {
                self.insert_deferred(key, entry);
            } else {
                sync_now.push(entry);
            }
        }
        sync_now.sort_by_key(|e| std::cmp::Reverse(e.depth));
        for entry in sync_now {
            if fsync_dir_file(&entry.dir).is_err() {
                self.record_failed_all(&entry.named);
            }
        }
    }

    // Retires an exact emptied source directory after rmdir and queues its surviving parent without clearing failures.
    pub(super) fn retire_removed_dir(&mut self, path: &Path, touched: &mut PathSet) {
        touched.remove(path);
        self.source_touched.remove(path);
        retain_named(&mut self.entries, |e| &mut e.named, |e, d| e.depth = d, |p| p != path);
        self.retain_deferred(|p| p != path);
        if let Some(parent) = path.parent() {
            self.source_touched.insert(parent);
        }
    }

    // Called only when a cancelled or taken-back copy deleted `root` from disk.
    pub(super) fn forget_tree(&mut self, root: &Path) {
        let keep = |p: &Path| p != root && !p.starts_with(root);
        retain_named(&mut self.entries, |e| &mut e.named, |e, d| e.depth = d, keep);
        self.retain_deferred(keep);
        self.source_touched.retain(keep);
        self.failed.retain(|p| keep(p));
    }

    pub(super) fn clear_fds(&mut self) {
        self.entries.clear();
    }

    // Flushes matching touched and pinned directories deepest-first, retiring confirmed exact entries and persisting errors.
    pub(super) fn flush_matching(
        &mut self,
        touched: &mut PathSet,
        dsts: Option<&[PathBuf]>,
    ) -> io::Result<()> {
        let matches = |dir: &Path| match dsts {
            Some(list) => list.iter().any(|dst| dir.starts_with(dst) || Some(dir) == dst.parent()),
            None => true,
        };
        let mut first: Option<io::Error> = None;
        let has_failed = match dsts {
            Some(_) => !self.failed.is_empty() && self.failed.iter().any(|dir| matches(dir)),
            None => self.any_failed || self.deferred_error.is_some() || !self.failed.is_empty(),
        };
        if has_failed {
            first = Some(io::Error::other("pinned directory unconfirmed"));
        }
        let matching_touched: Vec<PathBuf> = touched.iter().filter(|d| matches(d)).map(Path::to_path_buf).collect();
        let matching_source: Vec<PathBuf> = if dsts.is_none() { self.source_touched.iter().map(Path::to_path_buf).collect() } else { Vec::new() };
        let mut matching_deferred: Vec<(u64, u64)> = self.deferred.iter()
            .filter(|(_, def)| def.named.iter().any(|path| matches(path)))
            .map(|(&k, _)| k).collect();
        let mut pinned_now: Vec<(usize, (u64, u64))> = Vec::new();
        let mut pinned_after: Vec<(u64, u64)> = Vec::new();
        for (&key, entry) in &self.entries {
            if !entry.named.iter().any(|path| matches(path)) { continue; }
            let has_descendant = entry.named.iter().any(|p| {
                touched.has_prefix(p)
                    || (dsts.is_none() && self.source_touched.has_prefix(p))
                    || self.deferred_paths.has_prefix(p)
            });
            if has_descendant { pinned_after.push(key); } else { pinned_now.push((entry.depth, key)); }
        }
        pinned_now.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, key) in pinned_now {
            if let Some(entry) = self.entries.remove(&key)
                && let Err(e) = fsync_dir_file(&entry.dir)
            {
                self.record_failed_all(&entry.named);
                first.get_or_insert(e);
            }
        }
        if !matching_touched.is_empty() || !matching_source.is_empty() || !matching_deferred.is_empty() {
            while self.entries.len() > HELD_CAP.saturating_sub(2) {
                let Some(key) = self.demote_shallowest() else { break };
                pinned_after.retain(|k| *k != key);
                if self.deferred.get(&key).is_some_and(|d| d.named.iter().any(|p| matches(p))) {
                    matching_deferred.push(key);
                }
            }
        }
        let mut work: Vec<(usize, Work)> = Vec::new();
        for dir in matching_touched { work.push((dir.components().count(), Work::Touched(dir))); }
        for dir in matching_source { work.push((dir.components().count(), Work::Source(dir))); }
        for key in pinned_after {
            if let Some(entry) = self.entries.get(&key) { work.push((entry.depth, Work::Pinned(key))); }
        }
        for key in matching_deferred {
            if let Some(def) = self.deferred.get(&key) { work.push((def.depth, Work::Deferred(key))); }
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
                        Ok(()) => { self.remove_deferred(key); }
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
