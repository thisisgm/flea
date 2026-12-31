// Bounded deepest-first pinned directory sync set for restore batches and deferred Trash sessions.
use crate::backend::durable::note_peak_open;
use crate::backend::hometrash::sync_pinned_dir;
use crate::backend::opsreq::destdir::{resolve_held_dir, HeldTarget, WalkError};
use crate::oflags::{O_DIRECTORY, O_PATH};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

// Caps simultaneously held open directory descriptors in RestoreBatch and Deferred trash sessions to prevent EMFILE.
pub(crate) const MAX_OPEN_SYNC_DIRS: usize = 64;

struct PinnedEntry {
    key: Option<(u64, u64)>,
    depth: usize,
    path: PathBuf,
    dir: File,
}

struct DeferredEntry {
    key: (u64, u64),
    depth: usize,
    path: PathBuf,
}

enum SyncWork {
    Pinned(PinnedEntry),
    Deferred(DeferredEntry),
}

fn open_dir_direct(path: &Path) -> io::Result<File> {
    note_peak_open();
    let res = match OpenOptions::new().read(true).custom_flags(O_DIRECTORY).open(path) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            OpenOptions::new().read(true).custom_flags(O_PATH | O_DIRECTORY).open(path)
        }
        other => other,
    };
    note_peak_open();
    res
}

fn open_verified_dir(path: &Path, expected: (u64, u64)) -> io::Result<File> {
    let file = match resolve_held_dir(path).map_err(WalkError::into_io)? {
        HeldTarget::Pinned { dir, .. } => dir,
        HeldTarget::Direct(direct) => open_dir_direct(direct)?,
    };
    let meta = file.metadata()?;
    if (meta.dev(), meta.ino()) != expected {
        return Err(io::Error::other("pinned directory changed"));
    }
    Ok(file)
}

#[derive(Default)]
pub(crate) struct PinnedSyncSet {
    seen: HashSet<(u64, u64)>,
    entries: Vec<PinnedEntry>,
    deferred: Vec<DeferredEntry>,
    first_err: Option<io::Error>,
}

impl PinnedSyncSet {
    // Reserves `need` open fd slots BEFORE opening new descriptors, flushing non-ancestors deepest-first
    // and demoting the shallowest ancestor only if every open slot is an ancestor of `incoming`.
    pub(crate) fn reserve_for(&mut self, incoming: &Path, need: usize) {
        let limit = MAX_OPEN_SYNC_DIRS.saturating_sub(need);
        while self.entries.len() > limit {
            let mut kept = Vec::new();
            let mut evict = Vec::new();
            for entry in std::mem::take(&mut self.entries) {
                if incoming.starts_with(&entry.path) {
                    kept.push(entry);
                } else {
                    evict.push(entry);
                }
            }
            self.entries = kept;
            if !evict.is_empty() {
                let is_kept = |p: &Path| {
                    incoming.starts_with(p) || self.entries.iter().any(|e| e.path.starts_with(p))
                };
                let mut kept_def = Vec::new();
                let mut evict_def = Vec::new();
                for def in std::mem::take(&mut self.deferred) {
                    if is_kept(&def.path) {
                        kept_def.push(def);
                    } else {
                        evict_def.push(def);
                    }
                }
                self.deferred = kept_def;
                for entry in &evict {
                    if let Some(key) = entry.key {
                        self.seen.remove(&key);
                    }
                }
                for def in &evict_def {
                    self.seen.remove(&def.key);
                }
                self.cap_for_deferred(&mut evict, &mut evict_def);
                if !evict_def.is_empty() {
                    while self.entries.len() > MAX_OPEN_SYNC_DIRS.saturating_sub(2) {
                        if !self.demote_shallowest() {
                            break;
                        }
                    }
                }
                self.drain_sorted(evict, evict_def);
            } else if !self.demote_shallowest() {
                // Only metadata-error entries remain; flush the shallowest directly so the loop always progresses.
                if let Some(pos) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.depth).map(|(i, _)| i) {
                    let entry = self.entries.remove(pos);
                    if let Err(e) = sync_pinned_dir(&entry.dir) {
                        self.first_err.get_or_insert(e);
                    }
                } else {
                    break;
                }
            }
        }
    }

    pub(crate) fn push(&mut self, dir: File, path: PathBuf) {
        let depth = path.components().count();
        if let Ok(meta) = dir.metadata() {
            let key = (meta.dev(), meta.ino());
            if self.seen.contains(&key) {
                return;
            }
            if self.entries.len() >= MAX_OPEN_SYNC_DIRS {
                self.reserve_for(&path, 1);
            }
            self.seen.insert(key);
            self.entries.push(PinnedEntry { key: Some(key), depth, path, dir });
        } else {
            if self.entries.len() >= MAX_OPEN_SYNC_DIRS {
                self.reserve_for(&path, 1);
            }
            self.entries.push(PinnedEntry { key: None, depth, path, dir });
        }
    }

    pub(crate) fn push_ancestor(&mut self, path: PathBuf, expected_id: (u64, u64)) {
        if self.seen.contains(&expected_id) {
            return;
        }
        self.reserve_for(&path, 2);
        match open_verified_dir(&path, expected_id) {
            Ok(dir) => {
                let depth = path.components().count();
                self.seen.insert(expected_id);
                self.entries.push(PinnedEntry { key: Some(expected_id), depth, path, dir });
            }
            Err(e) => {
                self.first_err.get_or_insert(e);
            }
        }
    }

    pub(crate) fn note_error(&mut self, error: io::Error) {
        self.first_err.get_or_insert(error);
    }

    // Flushes and drops all open and deferred pins while preserving `first_err` for final `sync_all`.
    pub(crate) fn flush_retain_error(&mut self) {
        self.seen.clear();
        let mut evict = std::mem::take(&mut self.entries);
        let mut evict_def = std::mem::take(&mut self.deferred);
        self.cap_for_deferred(&mut evict, &mut evict_def);
        self.drain_sorted(evict, evict_def);
    }

    // Syncs all open and deferred entries strictly deepest-first, continuing to drain after errors,
    // and returns the first sync error seen across this session (including prior spills).
    pub(crate) fn sync_all(&mut self) -> io::Result<()> {
        self.flush_retain_error();
        match self.first_err.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn demote_shallowest(&mut self) -> bool {
        let Some(pos) = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.key.is_some())
            .min_by_key(|(_, e)| e.depth)
            .map(|(i, _)| i)
        else {
            return false;
        };
        let entry = self.entries.remove(pos);
        if let Some(key) = entry.key {
            self.deferred.push(DeferredEntry { key, depth: entry.depth, path: entry.path });
            return true;
        }
        false
    }

    fn cap_for_deferred(&self, evict: &mut Vec<PinnedEntry>, evict_def: &mut Vec<DeferredEntry>) {
        if evict_def.is_empty() {
            return;
        }
        let max_open = MAX_OPEN_SYNC_DIRS.saturating_sub(2);
        while self.entries.len() + evict.len() > max_open {
            let Some(pos) = evict
                .iter()
                .enumerate()
                .filter(|(_, e)| e.key.is_some())
                .min_by_key(|(_, e)| e.depth)
                .map(|(i, _)| i)
            else {
                break;
            };
            let entry = evict.remove(pos);
            if let Some(key) = entry.key {
                evict_def.push(DeferredEntry { key, depth: entry.depth, path: entry.path });
            }
        }
    }

    fn drain_sorted(&mut self, evict: Vec<PinnedEntry>, evict_def: Vec<DeferredEntry>) {
        let mut work: Vec<(usize, SyncWork)> = Vec::with_capacity(evict.len() + evict_def.len());
        work.extend(evict.into_iter().map(|entry| (entry.depth, SyncWork::Pinned(entry))));
        work.extend(evict_def.into_iter().map(|def| (def.depth, SyncWork::Deferred(def))));
        work.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, item) in work {
            match item {
                SyncWork::Pinned(entry) => {
                    if let Err(e) = sync_pinned_dir(&entry.dir) {
                        self.first_err.get_or_insert(e);
                    }
                }
                SyncWork::Deferred(def) => {
                    if let Err(e) = open_verified_dir(&def.path, def.key).and_then(|dir| sync_pinned_dir(&dir)) {
                        self.first_err.get_or_insert(e);
                    }
                }
            }
        }
    }
}
