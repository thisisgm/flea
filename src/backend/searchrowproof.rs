use super::{Cache, Meta};
use crate::backend::searchrowinodes::Change;
use std::path::Path;

impl Cache {
    pub(super) fn invalidate_inode_changes(&mut self, change: Change) {
        match change {
            Change::Clean => {}
            Change::Dirty(paths) => {
                for path in paths {
                    self.entries.remove(&path);
                }
            }
            Change::Lost => self.entries.clear(),
        }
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
        for entry in self.entries.values_mut() {
            entry.published = self.reuse_rendered;
        }
    }

    pub(in crate::backend) fn has_unchanged_inode(&self, generation: u64, path: &Path, shown: &Meta) -> bool {
        self.published_generation == Some(generation)
            && self.reuse_rendered && self.inodes.covered(path) && shown.watch.is_some()
            && self.entries.get(path).is_some_and(|entry| {
                entry.published && entry.meta.ino == shown.ino && entry.meta.dev == shown.dev
            })
    }
}
