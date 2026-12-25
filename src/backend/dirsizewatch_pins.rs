// Pins held by one watched folder size walk, either flat watch descriptors or an incremental Tree.
use super::{lock, tree, TreeWatch};
use crate::backend::dirsize::Stop;
use std::ffi::c_int;
use std::path::Path;

// The watches one walk armed, one per folder it read; an empty set never armed its own start.
#[derive(Default)]
pub struct Pins {
    pub(super) watch: Option<TreeWatch>,
    pub(super) wds: Vec<c_int>,
    pub(super) whole: bool,
    // The walked folder's (device, inode), since a rename above it fires no watch below.
    pub(super) root: Option<(u64, u64)>,
    pub(super) tree: Option<tree::Tree>,
}

impl Pins {
    pub(super) fn from_wds(
        watch: TreeWatch,
        wds: Vec<c_int>,
        whole: bool,
        root: Option<(u64, u64)>,
    ) -> Self {
        Self {
            watch: Some(watch),
            wds,
            whole,
            root,
            tree: None,
        }
    }

    pub(super) fn from_tree(watch: TreeWatch, root: Option<(u64, u64)>, tree: tree::Tree) -> Self {
        Self {
            watch: Some(watch),
            wds: Vec::new(),
            whole: true,
            root,
            tree: Some(tree),
        }
    }

    // Every counted folder watched from before its read, and none changed since.
    pub fn fresh(&self) -> bool {
        let Some(watch) = &self.watch else {
            return false;
        };
        if !self.whole {
            return false;
        }
        if let Some(tree) = &self.tree {
            return tree.is_fresh(watch);
        }
        if self.wds.is_empty() {
            return false;
        }
        let inner = lock(&watch.0);
        self.wds
            .iter()
            .all(|wd| inner.folders.get(wd).is_some_and(|folder| !folder.changed))
    }

    pub(crate) fn can_refresh(&self) -> bool {
        self.whole && self.tree.is_some()
    }

    pub(crate) fn refreshable(&self) -> bool {
        self.whole
            && self
                .watch
                .as_ref()
                .zip(self.tree.as_ref())
                .is_some_and(|(watch, tree)| tree.refreshable(watch))
    }

    pub(in crate::backend) fn refresh(
        &mut self,
        path: &Path,
        stop: Stop<'_>,
        mounts: &str,
    ) -> Option<u64> {
        let (Some(watch), Some(tree)) = (&self.watch, &mut self.tree) else {
            return None;
        };
        if !self.whole {
            return None;
        }
        tree.refresh(path, stop, watch, mounts)
    }

    pub(crate) fn watches(&self) -> usize {
        self.tree
            .as_ref()
            .map_or(self.wds.len(), tree::Tree::watches)
    }

    #[cfg(test)]
    pub(super) fn first_wd(&self) -> c_int {
        self.tree
            .as_ref()
            .and_then(tree::Tree::first_wd)
            .unwrap_or_else(|| self.wds[0])
    }

    #[cfg(test)]
    pub(super) fn clear_for_test(&mut self) {
        self.wds.clear();
        if let Some(tree) = &mut self.tree {
            tree.clear_wds_for_test();
        }
    }
}

impl TreeWatch {
    pub(in crate::backend::dirsizewatch) fn tree_fresh(
        &self,
        nodes: &[tree::Node],
        checked_gen: u64,
    ) -> bool {
        let inner = lock(&self.0);
        if inner.generation == checked_gen {
            return true;
        }
        if let Some(recent) = inner.recent_since(checked_gen) {
            drop(inner);
            return !nodes
                .iter()
                .any(|node| node.alive && recent.contains(&node.wd));
        }
        nodes
            .iter()
            .filter(|node| node.alive)
            .all(|node| inner.folders.get(&node.wd).is_some_and(|f| !f.changed))
    }

    pub(in crate::backend::dirsizewatch) fn collect_dirty(
        &self,
        nodes: &[tree::Node],
        checked_gen: u64,
    ) -> (u64, Vec<usize>) {
        let inner = lock(&self.0);
        let epoch = inner.generation;
        if epoch == checked_gen {
            return (epoch, Vec::new());
        }
        if let Some(recent) = inner.recent_since(checked_gen) {
            drop(inner);
            let dirty = nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| node.alive && recent.contains(&node.wd))
                .map(|(idx, _)| idx)
                .collect();
            return (epoch, dirty);
        }
        let dirty = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.alive && inner.folders.get(&node.wd).is_none_or(|f| f.changed))
            .map(|(idx, _)| idx)
            .collect();
        (epoch, dirty)
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        let Some(watch) = &self.watch else { return };
        let mut wds = std::mem::take(&mut self.wds);
        if let Some(mut tree) = self.tree.take() {
            wds.append(&mut tree.take_wds());
        }
        watch.retire_wds(wds);
    }
}
