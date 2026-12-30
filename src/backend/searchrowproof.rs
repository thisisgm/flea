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

    pub(in crate::backend) fn has_unchanged_inode(&self, path: &Path, shown: &Meta) -> bool {
        self.reuse_rendered && self.inodes.covered(path) && shown.watch.is_some()
            && self.entries.get(path).is_some_and(|entry| {
                entry.meta.ino == shown.ino && entry.meta.dev == shown.dev
            })
    }
}
