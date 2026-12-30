use super::{Cache, Entry, Meta};
use crate::backend::searchrowinodes::Change;
use std::path::Path;

#[derive(Default)]
pub(super) struct InodeEvictions {
    nonempty: bool,
    empty: bool,
    // Coverage loss can require a second look after a quiet recheck consumes empty.
    evicted_empty: bool,
}

impl InodeEvictions {
    fn remember_empty(&mut self, entry: &Entry, generation: Option<u64>, armed: bool) {
        self.evicted_empty |= armed && generation == Some(entry.observed_gen)
            && entry.meta.mode & super::S_IFMT == libc::S_IFREG && entry.meta.size == 0;
    }

    fn record(&mut self, entry: &Entry, generation: Option<u64>, armed: bool) {
        self.remember_empty(entry, generation, armed);
        if generation == Some(entry.observed_gen) && entry.meta.mode & super::S_IFMT == libc::S_IFREG {
            if entry.meta.size == 0 {
                self.empty = true;
            } else {
                self.nonempty = true;
            }
        }
    }

    fn lose_coverage(&mut self, armed: bool) {
        if armed {
            self.empty |= std::mem::take(&mut self.evicted_empty);
        }
    }
}

impl Cache {
    pub(super) fn invalidate_inode_changes(&mut self, change: Change, armed: bool) {
        match change {
            Change::Clean => {}
            Change::Dirty(paths) => {
                for path in paths {
                    if let Some(entry) = self.entries.remove(&path) {
                        self.inode_evictions.record(&entry, self.published_generation, armed);
                    } else {
                        // A quiet close can evict an empty row while its inode watch stays armed.
                        self.inode_evictions.empty = true;
                    }
                }
            }
            Change::Lost => self.lose_inode_proof(armed),
        }
    }

    pub(super) fn clear_after_watch_loss(&mut self) {
        self.lose_inode_proof(self.inodes.is_armed());
        self.clear();
    }

    pub(super) fn discard_after_watch_loss(&mut self) {
        self.lose_inode_proof(self.inodes.is_armed());
        self.discard_descriptor();
    }

    pub(super) fn lose_inode_proof(&mut self, armed: bool) {
        for entry in self.entries.values() {
            self.inode_evictions.record(entry, self.published_generation, false);
        }
        self.entries.clear();
        self.inode_evictions.lose_coverage(armed);
    }

    pub(super) fn clear_rows(&mut self) {
        self.reuse_rendered = false;
        self.linked.clear();
        let armed = self.inodes.is_armed();
        for (_, entry) in self.entries.drain() {
            self.inode_evictions.remember_empty(&entry, self.published_generation, armed);
        }
        self.inode_evictions.lose_coverage(armed);
        self.inodes.clear();
        self.requested.clear();
        self.bytes = 0;
    }

    pub(super) fn evict_unrequested(&mut self) {
        let armed = self.inodes.is_armed();
        self.entries.retain(|path, entry| {
            if self.requested.contains(path) { return true; }
            self.inode_evictions.remember_empty(entry, self.published_generation, armed);
            false
        });
    }

    pub(super) fn evict_entry(&mut self, path: &Path) {
        if let Some(entry) = self.entries.remove(path) {
            self.inode_evictions.remember_empty(&entry, self.published_generation, self.inodes.is_armed());
            self.bytes = self.bytes.saturating_sub(entry.bytes(path));
        }
    }

    #[cfg(test)]
    pub(in crate::backend) fn inode_path_covered(&self, path: &Path) -> bool {
        self.inodes.covered(path)
    }

    pub(super) fn invalidate_entry_paths(
        entries: &mut std::collections::HashMap<std::path::PathBuf, Entry, super::PathState>,
        parent: &Path,
        changed: &Path,
        generation: Option<u64>,
        evictions: &mut InodeEvictions,
        armed: bool,
    ) {
        entries.retain(|path, entry| {
            let evict = path.starts_with(changed) || entry.directory && path == parent;
            if evict {
                evictions.record(entry, generation, armed);
            }
            !evict
        });
    }

    pub(in crate::backend) fn dirty_inode(&self, generation: u64) -> bool {
        self.published_generation == Some(generation) && self.inode_evictions.nonempty
    }

    pub(in crate::backend) fn take_empty_inode_evictions(&mut self, generation: u64) -> bool {
        self.published_generation == Some(generation) && std::mem::take(&mut self.inode_evictions.empty)
    }

    // Only drain the coverage armed before the published read. Rearming could miss the write.
    pub(in crate::backend) fn check_window_inodes(&mut self) {
        self.drain();
        let armed = self.inodes.is_armed();
        let change = self.inodes.unchanged_change();
        self.invalidate_inode_changes(change, armed);
        self.recount();
    }

    // Only a published listing can start a new coverage interval. Every eviction drops its proof.
    pub(in crate::backend) fn publish_coverage(&mut self, generation: u64) {
        if self.published_generation == Some(generation) { return; }
        self.published_generation = Some(generation);
        self.inode_evictions = InodeEvictions::default();
        for entry in self.entries.values_mut() {
            entry.published = self.reuse_rendered;
            // A warm read serves or evicts every retained entry. A cold read serves none.
            if self.reuse_rendered {
                entry.observed_gen = generation;
            }
        }
    }

    pub(in crate::backend) fn has_unchanged_inode(&self, generation: u64, path: &Path, shown: &Meta) -> bool {
        shown.watch.is_some() && self.has_unchanged_inode_identity(generation, path, shown.dev, shown.ino)
    }

    pub(in crate::backend) fn has_unchanged_inode_identity(
        &self, generation: u64, path: &Path, dev: u64, ino: Option<u64>,
    ) -> bool {
        self.published_generation == Some(generation)
            && self.reuse_rendered && self.inodes.covered(path)
            && self.entries.get(path).is_some_and(|entry| {
                entry.published && entry.meta.ino == ino && entry.meta.dev == dev
            })
    }
}

impl Entry {
    pub(super) fn bytes(&self, path: &Path) -> usize {
        path.as_os_str().len() + self.meta.target.len() + std::mem::size_of::<Self>()
            + self.rendered.as_ref().map_or(0, |(row, kind)| row.len() + kind.len())
    }
}
