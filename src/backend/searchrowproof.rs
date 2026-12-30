use super::{Cache, Entry, Meta};
use crate::backend::searchrowinodes::Change;
use std::path::Path;

impl Cache {
    pub(super) fn invalidate_inode_changes(&mut self, change: Change) {
        match change {
            Change::Clean => {}
            Change::Dirty(paths) => {
                for path in paths {
                    if self.entries.remove(&path).is_some_and(|entry| entry.needs_inode_proof()) {
                        self.dirty_inode_gen = self.published_generation;
                    }
                }
            }
            Change::Lost => self.lose_inode_proof(),
        }
    }

    pub(super) fn clear_after_watch_loss(&mut self) {
        self.lose_inode_proof();
        self.clear();
    }

    pub(super) fn discard_after_watch_loss(&mut self) {
        self.lose_inode_proof();
        self.discard_descriptor();
    }

    fn lose_inode_proof(&mut self) {
        if self.entries.values().any(Entry::needs_inode_proof) {
            self.dirty_inode_gen = self.published_generation;
        }
        self.entries.clear();
    }

    pub(super) fn invalidate_entry_paths(
        entries: &mut std::collections::HashMap<std::path::PathBuf, Entry, super::PathState>,
        parent: &Path,
        changed: &Path,
        generation: Option<u64>,
        dirty: &mut Option<u64>,
    ) {
        entries.retain(|path, entry| {
            let evict = path.starts_with(changed) || entry.directory && path == parent;
            if evict && entry.needs_inode_proof() {
                *dirty = generation;
            }
            !evict
        });
    }

    pub(in crate::backend) fn dirty_inode(&self, generation: u64) -> bool {
        self.dirty_inode_gen == Some(generation)
    }

    // Only drain the coverage armed before the published read. Rearming could miss the write.
    pub(in crate::backend) fn check_window_inodes(&mut self) {
        self.drain();
        let change = self.inodes.unchanged_change();
        self.invalidate_inode_changes(change);
        self.recount();
    }

    // Only a published listing can start a new coverage interval. Every eviction drops its proof.
    pub(in crate::backend) fn publish_coverage(&mut self, generation: u64) {
        if self.published_generation == Some(generation) { return; }
        self.published_generation = Some(generation);
        self.dirty_inode_gen = None;
        for entry in self.entries.values_mut() {
            entry.published = self.reuse_rendered;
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
    // Empty regular files have no bytes to hide behind equal stat facts.
    fn needs_inode_proof(&self) -> bool {
        self.meta.mode & super::S_IFMT == libc::S_IFREG && self.meta.size != 0
    }
}
