// Bounded pinned-directory tracking for durable held-folder transfers and merges.
use super::{fsync_dir, seam_flush, HELD_CAP};
#[cfg(test)]
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

// `/proc/self/fd/<n>` is a kernel magic symlink to an already-pinned directory, so open with O_DIRECTORY only.
fn open_pinned_fd(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_DIRECTORY)
        .open(path)
}

#[cfg(test)]
thread_local! {
    static FAIL_DIR_ID: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn test_set_fail_dir_id(id: Option<(u64, u64)>) {
    FAIL_DIR_ID.with(|v| v.set(id));
}

#[cfg(test)]
pub(super) fn reset_fail_dir_id() {
    FAIL_DIR_ID.with(|v| v.set(None));
}

pub(super) fn fsync_dir_open(file: &File) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_DIR_ID.with(|v| v.get()).is_some_and(|id| file.metadata().is_ok_and(|m| (m.dev(), m.ino()) == id)) {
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
        Self {
            dir,
            named: vec![named.to_path_buf()],
            depth: named.components().count(),
        }
    }

    fn add_named(&mut self, named: &Path) {
        if !self.named.iter().any(|existing| existing == named) {
            self.depth = self.depth.max(named.components().count());
            self.named.push(named.to_path_buf());
        }
    }
}

enum Pending {
    Touched(PathBuf),
    Pinned((u64, u64)),
}

#[derive(Default)]
pub(super) struct PinnedDirs {
    entries: HashMap<(u64, u64), Entry>,
    // Exact named directories whose pinned open or cap-eviction sync failed; never erased by a parent sync.
    failed: Vec<(PathBuf, usize)>,
    // Sticky across cap evictions so final finish never reports ok=true after an earlier directory sync failure.
    any_failed: bool,
}

impl PinnedDirs {
    pub(super) fn touch_path(&mut self, pinned_dir: &Path, named_dir: &Path) {
        if let Ok(meta) = pinned_dir.metadata() {
            let key = (meta.dev(), meta.ino());
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.add_named(named_dir);
                return;
            }
        }
        match open_pinned_fd(pinned_dir) {
            Ok(file) => self.insert(file, named_dir),
            Err(_) => self.record_failed(named_dir),
        }
    }

    pub(super) fn touch_file(&mut self, dir: &File, named_dir: &Path) {
        if let Ok(meta) = dir.metadata() {
            let key = (meta.dev(), meta.ino());
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.add_named(named_dir);
                return;
            }
            if self.entries.len() >= HELD_CAP {
                self.flush_cap();
            }
            if let Ok(cloned) = dir.try_clone() {
                self.entries.insert(key, Entry::new(cloned, named_dir));
                return;
            }
        }
        self.record_failed(named_dir);
    }

    fn insert(&mut self, file: File, named_dir: &Path) {
        let Ok(meta) = file.metadata() else {
            self.record_failed(named_dir);
            return;
        };
        let key = (meta.dev(), meta.ino());
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.add_named(named_dir);
            return;
        }
        if self.entries.len() >= HELD_CAP {
            self.flush_cap();
        }
        self.entries.insert(key, Entry::new(file, named_dir));
    }

    fn record_failed(&mut self, named_dir: &Path) {
        let depth = named_dir.components().count();
        if !self.failed.iter().any(|(p, _)| p == named_dir) {
            self.failed.push((named_dir.to_path_buf(), depth));
        }
    }

    // Evicts held pinned descriptors deepest-first when reaching HELD_CAP, preserving every failure.
    fn flush_cap(&mut self) {
        let mut batch: Vec<Entry> = self.entries.drain().map(|(_, entry)| entry).collect();
        batch.sort_by_key(|entry| std::cmp::Reverse(entry.depth));
        for entry in batch {
            if fsync_dir_file(&entry.dir).is_err() {
                self.any_failed = true;
                for path in entry.named {
                    self.record_failed(&path);
                }
            }
        }
    }

    // Called only when a cancelled or taken-back copy deleted `root` from disk.
    pub(super) fn forget_tree(&mut self, root: &Path) {
        self.entries.retain(|_, entry| {
            entry.named.retain(|p| p != root && !p.starts_with(root));
            entry.depth = entry.named.iter().map(|p| p.components().count()).max().unwrap_or(0);
            !entry.named.is_empty()
        });
        self.failed.retain(|(p, _)| p != root && !p.starts_with(root));
    }

    pub(super) fn clear_fds(&mut self) {
        self.entries.clear();
    }

    // Flushes matching touched and pinned directories deepest-first, retiring only confirmed exact entries.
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
            Some(_) => self.failed.iter().any(|(dir, _)| matches(dir)),
            None => self.any_failed || !self.failed.is_empty(),
        };
        if has_failed {
            first = Some(io::Error::other("pinned directory unconfirmed"));
        }
        let mut work: Vec<(usize, Pending)> = Vec::new();
        for dir in touched.iter() {
            if matches(dir) {
                work.push((dir.components().count(), Pending::Touched(dir.clone())));
            }
        }
        for (&key, entry) in &self.entries {
            if entry.named.iter().any(|path| matches(path)) {
                work.push((entry.depth, Pending::Pinned(key)));
            }
        }
        work.sort_by_key(|(depth, _)| std::cmp::Reverse(*depth));
        for (_, item) in work {
            match item {
                Pending::Touched(dir) => {
                    if let Err(e) = fsync_dir(&dir) {
                        first.get_or_insert(e);
                    }
                }
                Pending::Pinned(key) => {
                    if let Some(entry) = self.entries.get(&key) {
                        match fsync_dir_file(&entry.dir) {
                            Ok(()) => {
                                self.entries.remove(&key);
                            }
                            Err(e) => {
                                first.get_or_insert(e);
                            }
                        }
                    }
                }
            }
        }
        match first {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}
