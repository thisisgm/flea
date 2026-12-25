// Watched folder tree with per-folder byte contributions for incremental dirty-folder refresh.
use super::{TreeWatch, NO_WD};
use crate::backend::dirsize::{stat, Stop};
use foldhash::{HashMap, HashMapExt};
use std::ffi::{c_int, CStr};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "dirsizetree_build.rs"]
pub(super) mod build;
#[path = "dirsizetree_scan.rs"]
mod scan;

const NONE: u32 = u32::MAX;
// Past this many changed folders, a parallel full walk beats individual ancestor opens.
const MAX_DIRTY: usize = 128;
// Past this age from the last full walk, fall back to a full walk to reconcile outside hard links.
pub(super) const MAX_REFRESH_AGE: Duration = Duration::from_secs(60);

pub(super) struct Node {
    pub(super) ino: u64,
    pub(super) self_bytes: u64,
    pub(super) files_bytes: u64,
    pub(super) wd: c_int,
    pub(super) parent: u32,
    pub(super) first_child: u32,
    pub(super) next_sibling: u32,
    pub(super) name_start: u32,
    pub(super) name_len: u16,
    pub(super) alive: bool,
}

pub(crate) struct Tree {
    pub(super) dev: u64,
    pub(super) mount: Option<u64>,
    pub(super) nodes: Vec<Node>,
    pub(super) names: Vec<u8>,
    pub(super) live: usize,
    pub(super) total_bytes: u64,
    pub(super) checked_gen: u64,
    pub(super) walked_at: Instant,
    pub(super) sub_mounts: Vec<scan::SubMount>,
}

impl Tree {
    pub(crate) fn watches(&self) -> usize {
        self.live
    }

    pub(crate) fn is_fresh(&self, watch: &TreeWatch) -> bool {
        watch.tree_fresh(&self.nodes, self.checked_gen)
    }

    pub(crate) fn refreshable(&self, watch: &TreeWatch) -> bool {
        if self.walked_at.elapsed() >= MAX_REFRESH_AGE {
            return false;
        }
        let (_, dirty) = watch.collect_dirty(&self.nodes, self.checked_gen);
        dirty.len() <= MAX_DIRTY && dirty.len().saturating_mul(2) <= self.live
    }

    pub(crate) fn take_wds(&mut self) -> Vec<c_int> {
        let mut wds = Vec::with_capacity(self.live);
        for node in &mut self.nodes {
            let wd = std::mem::replace(&mut node.wd, NO_WD);
            if wd != NO_WD {
                wds.push(wd);
            }
            node.alive = false;
        }
        self.live = 0;
        wds
    }

    #[cfg(test)]
    pub(crate) fn first_wd(&self) -> Option<c_int> {
        self.nodes
            .iter()
            .find(|node| node.alive && node.wd != NO_WD)
            .map(|node| node.wd)
    }

    #[cfg(test)]
    pub(crate) fn clear_wds_for_test(&mut self) {
        for node in &mut self.nodes {
            node.wd = NO_WD;
            node.alive = false;
        }
        self.live = 0;
    }

    // Re-scans only folders whose watch fired; returns None if anything calls for a full walk.
    pub(super) fn refresh(
        &mut self,
        root_path: &Path,
        stop: Stop<'_>,
        watch: &TreeWatch,
        mounts: &str,
    ) -> Option<u64> {
        if stop.requested()
            || self.nodes.is_empty()
            || !self.nodes[0].alive
            || self.walked_at.elapsed() >= MAX_REFRESH_AGE
            || crate::backend::mountinfo::mount_type_in(root_path, mounts).as_deref()
                == Some("autofs")
        {
            return None;
        }
        #[cfg(test)]
        REFRESH_STAT_CALLS.with(|calls| calls.set(calls.get() + 1));
        let root_entry = stat::at(root_path)?;
        let root_id = (self.dev, self.nodes[0].ino, self.mount);
        if root_entry.identity() != root_id
            || !scan::watchable_root(root_path, &root_entry, mounts)
            || self.sub_mounts != scan::sub_mounts(root_path, mounts)
        {
            return None;
        }
        let (gen_before, mut dirty) = watch.collect_dirty(&self.nodes, self.checked_gen);
        if dirty.is_empty() {
            self.checked_gen = gen_before;
            return Some(self.total_bytes);
        }
        if dirty.len() > MAX_DIRTY || dirty.len().saturating_mul(2) > self.live {
            return None;
        }
        dirty.sort_unstable_by_key(|&idx| self.depth(idx));
        let mut retired = Vec::new();
        let mut buf = [0u8; 32 * 1024];
        for idx in dirty {
            if !self.nodes[idx].alive {
                continue;
            }
            if !self.refresh_node(root_path, idx, stop, watch, &mut retired, &mut buf) {
                watch.retire_wds(retired);
                return None;
            }
        }
        watch.retire_wds(retired);
        // Confirm the root path still names the same folder after all refreshes, matching walk_from.
        if stat::at(root_path).is_none_or(|meta| meta.identity() != root_id) {
            return None;
        }
        // Bound arena growth after heavy deletions or renames by falling back to a clean walk.
        if self.nodes.len() > self.live.saturating_mul(2).saturating_add(64)
            || self.names.len() > self.live.saturating_mul(64).saturating_add(65_536)
        {
            return None;
        }
        self.checked_gen = gen_before;
        Some(self.total_bytes)
    }

    fn refresh_node(
        &mut self,
        root_path: &Path,
        idx: usize,
        stop: Stop<'_>,
        watch: &TreeWatch,
        retired: &mut Vec<c_int>,
        buf: &mut [u8],
    ) -> bool {
        if stop.requested() {
            return false;
        }
        let Some((dir, parent_dir)) = self.open_node(root_path, idx) else {
            return false;
        };
        let old_wd = std::mem::replace(&mut self.nodes[idx].wd, NO_WD);
        if old_wd != NO_WD {
            watch.retire_one(old_wd);
        }
        let Some(new_wd) = watch.arm_fd(&dir) else {
            return false;
        };
        self.nodes[idx].wd = new_wd;
        let Some(scanned) = scan::scan_dir(&dir, self.dev, self.mount, stop, buf) else {
            return false;
        };
        let node_id = (self.dev, self.nodes[idx].ino, self.mount);
        let Some(entry) = stat::of(&dir) else {
            return false;
        };
        if entry.identity() != node_id || entry.nlink == 0 {
            return false;
        }
        // Confirm the folder was not moved out of its parent between open and watch arming.
        if let Some(parent_dir) = &parent_dir {
            let Ok(name) = CStr::from_bytes_with_nul(self.name_bytes(idx)) else {
                return false;
            };
            if stat::child(parent_dir, name, false).is_none_or(|meta| meta.identity() != node_id) {
                return false;
            }
        }
        let mut existing = HashMap::new();
        let mut child = self.nodes[idx].first_child;
        while child != NONE {
            let next = self.nodes[child as usize].next_sibling;
            existing.insert(self.nodes[child as usize].ino, child);
            child = next;
        }
        let mut new_first = NONE;
        for (range, child_ino, child_size) in scanned.dirs {
            let name_nul = &scanned.names[range];
            if let Some(child_idx) = existing.remove(&child_ino) {
                let ci = child_idx as usize;
                if self.name_bytes(ci) != name_nul {
                    let Some((start, len)) = push_name(&mut self.names, name_nul) else {
                        self.nodes[idx].first_child = new_first;
                        return false;
                    };
                    self.nodes[ci].name_start = start;
                    self.nodes[ci].name_len = len;
                }
                let old_self = self.nodes[ci].self_bytes;
                if !self.adjust_bytes(old_self, child_size) {
                    self.nodes[idx].first_child = new_first;
                    return false;
                }
                self.nodes[ci].self_bytes = child_size;
                self.nodes[ci].next_sibling = new_first;
                new_first = child_idx;
            } else {
                let Some(added) = self.add_subtree(
                    scan::SubtreeRoot {
                        parent_dir: &dir,
                        parent_idx: idx as u32,
                        name_nul,
                        ino: child_ino,
                    },
                    stop,
                    watch,
                    buf,
                ) else {
                    self.nodes[idx].first_child = new_first;
                    for gone in existing.into_values() {
                        let _ = self.prune(gone, retired);
                    }
                    return false;
                };
                self.nodes[added as usize].next_sibling = new_first;
                new_first = added;
            }
        }
        self.nodes[idx].first_child = new_first;
        for gone in existing.into_values() {
            if !self.prune(gone, retired) {
                return false;
            }
        }
        let old = self.nodes[idx]
            .self_bytes
            .checked_add(self.nodes[idx].files_bytes);
        let new = entry.size.checked_add(scanned.files_bytes);
        let (Some(old), Some(new)) = (old, new) else {
            return false;
        };
        if !self.adjust_bytes(old, new) {
            return false;
        }
        self.nodes[idx].self_bytes = entry.size;
        self.nodes[idx].files_bytes = scanned.files_bytes;
        true
    }

    fn adjust_bytes(&mut self, sub: u64, add: u64) -> bool {
        let Some(total) = self
            .total_bytes
            .checked_sub(sub)
            .and_then(|value| value.checked_add(add))
        else {
            return false;
        };
        self.total_bytes = total;
        true
    }

    fn prune(&mut self, root: u32, retired: &mut Vec<c_int>) -> bool {
        let mut stack = vec![root];
        while let Some(idx) = stack.pop() {
            let node = &mut self.nodes[idx as usize];
            if !node.alive {
                continue;
            }
            let Some(bytes) = node.self_bytes.checked_add(node.files_bytes) else {
                return false;
            };
            let Some(next_total) = self.total_bytes.checked_sub(bytes) else {
                return false;
            };
            node.alive = false;
            self.live = self.live.saturating_sub(1);
            self.total_bytes = next_total;
            let wd = std::mem::replace(&mut node.wd, NO_WD);
            if wd != NO_WD {
                retired.push(wd);
            }
            let mut child = std::mem::replace(&mut node.first_child, NONE);
            while child != NONE {
                let next = self.nodes[child as usize].next_sibling;
                self.nodes[child as usize].next_sibling = NONE;
                stack.push(child);
                child = next;
            }
        }
        true
    }

    fn depth(&self, mut idx: usize) -> usize {
        let limit = self.nodes.len();
        let mut depth = 0;
        while self.nodes[idx].parent != NONE && depth < limit {
            idx = self.nodes[idx].parent as usize;
            depth += 1;
        }
        depth
    }

    fn open_node(&self, root_path: &Path, mut idx: usize) -> Option<(File, Option<File>)> {
        let limit = self.nodes.len();
        let mut chain = Vec::new();
        while idx != 0 {
            if chain.len() >= limit {
                return None;
            }
            chain.push(idx);
            let parent = self.nodes[idx].parent;
            if parent == NONE {
                return None;
            }
            idx = parent as usize;
        }
        let mut dir = stat::open_same(root_path, (self.dev, self.nodes[0].ino, self.mount))?;
        let mut parent_dir = None;
        for (pos, &step) in chain.iter().rev().enumerate() {
            let name = CStr::from_bytes_with_nul(self.name_bytes(step)).ok()?;
            let next = stat::open_same_at(
                dir.as_raw_fd(),
                name,
                (self.dev, self.nodes[step].ino, self.mount),
            )?;
            if pos + 1 == chain.len() {
                parent_dir = Some(dir);
            }
            dir = next;
        }
        Some((dir, parent_dir))
    }

    fn name_bytes(&self, idx: usize) -> &[u8] {
        let start = self.nodes[idx].name_start as usize;
        let end = start + self.nodes[idx].name_len as usize;
        &self.names[start..end]
    }
}

pub(super) fn push_name(names: &mut Vec<u8>, bytes: &[u8]) -> Option<(u32, u16)> {
    let start = u32::try_from(names.len()).ok()?;
    let len = u16::try_from(bytes.len()).ok()?;
    names.extend_from_slice(bytes);
    Some((start, len))
}

#[cfg(test)]
thread_local! {
    pub(super) static REFRESH_STAT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[path = "dirsizetree_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dirsizetree_reconcile_tests.rs"]
mod reconcile_tests;
