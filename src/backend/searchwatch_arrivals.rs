use super::super::{extclass, iomount, mountinfo::MountTable, statx};
use super::{RowTouch, ISDIR, MOVED_FROM, MOVED_TO, TOUCHED_CAP};
use foldhash::HashMap;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Included, Unbounded};
use std::path::{Path, PathBuf};

// One common directory and the strongest reason bound the discarded path detail.
pub(in crate::backend) struct LostTouch {
    pub(in crate::backend) dir: PathBuf,
    pub(in crate::backend) kind: RowTouch,
}

impl LostTouch {
    pub(super) fn record(summary: &mut Option<Self>, path: &Path, kind: RowTouch) {
        let dir = path.parent().unwrap_or(Path::new(""));
        if let Some(summary) = summary {
            summary.include(dir, kind);
        } else {
            *summary = Some(Self {
                dir: dir.to_path_buf(),
                kind,
            });
        }
    }

    pub(super) fn merge(summary: &mut Option<Self>, other: Self) {
        if let Some(summary) = summary {
            summary.include(&other.dir, other.kind);
        } else {
            *summary = Some(other);
        }
    }

    fn include(&mut self, dir: &Path, kind: RowTouch) {
        self.kind = self.kind.max(kind);
        let mut prefix = self.dir.components();
        let mut incoming = dir.components();
        if prefix.by_ref().any(|part| incoming.next() != Some(part)) {
            for _ in 0..=prefix.count() {
                self.dir.pop();
            }
        }
    }
}

pub(super) type PendingFileMoves = HashMap<u32, (PathBuf, bool)>;

// Row reasons can be overwritten by later events. Keep name continuity independently.
#[derive(Default)]
pub(in crate::backend) struct FileArrivals {
    paths: BTreeSet<PathBuf>,
    departures: BTreeSet<PathBuf>,
    // Paired non-directory moves of pre-existing paths (from -> to) for split-burst continuity.
    moved: BTreeMap<PathBuf, PathBuf>,
    lost_departures: bool,
    uncertain: bool,
}

impl FileArrivals {
    pub(in crate::backend) fn seen(&self) -> bool {
        self.uncertain || !self.paths.is_empty()
    }

    pub(in crate::backend) fn may_link(&self) -> bool {
        self.uncertain
    }

    pub(super) fn has_arrival(&self, path: &Path) -> bool {
        !self.uncertain && self.paths.contains(path)
    }

    pub(super) fn arrive_event(
        &mut self,
        moves: &mut PendingFileMoves,
        path: &Path,
        mask: u32,
        cookie: u32,
    ) {
        if mask & ISDIR != 0 {
            if mask & MOVED_TO != 0
                && let Some((from, true)) = moves.remove(&cookie)
            {
                self.depart(from);
            }
            return;
        }
        if mask & MOVED_TO != 0
            && let Some((from, was_arrival)) = moves.remove(&cookie)
        {
            if was_arrival {
                self.move_arrival(&from, path.to_path_buf());
            } else {
                self.move_existing(&from, path.to_path_buf());
            }
        } else {
            self.record(path);
        }
    }

    pub(super) fn depart_event(
        &mut self,
        moves: &mut PendingFileMoves,
        path: PathBuf,
        mask: u32,
        cookie: u32,
    ) {
        if mask & ISDIR == 0 && mask & MOVED_FROM != 0 && cookie != 0 {
            if self.has_arrival(&path) {
                if let Some((old, true)) = moves.insert(cookie, (path, true)) {
                    self.depart(old);
                }
                return;
            }
            let clean = !self.uncertain && !self.lost_departures && !self.departed(&path);
            self.depart(path.clone());
            if clean
                && !self.uncertain
                && !self.lost_departures
                && let Some((old, true)) = moves.insert(cookie, (path, false))
            {
                self.depart(old);
            }
        } else {
            self.depart(path);
        }
    }

    pub(super) fn flush_moves(&mut self, moves: PendingFileMoves) {
        for (_, (from, was_arrival)) in moves {
            if was_arrival {
                self.depart(from);
            }
        }
    }

    pub(super) fn record(&mut self, path: &Path) {
        if self.uncertain {
            return;
        }
        if self.paths.len() == TOUCHED_CAP
            || self.departed(path)
            || !self.paths.insert(path.to_path_buf())
        {
            self.lose_paths();
        }
    }

    // A paired non-directory move transfers an arriving inode to its destination, where resolve_links checks it.
    pub(super) fn move_arrival(&mut self, from: &Path, to: PathBuf) {
        if self.uncertain {
            return;
        }
        if from == to
            || self.lost_departures
            || !self.paths.remove(from)
            || self
                .paths
                .range::<Path, _>((Included(from), Unbounded))
                .next()
                .is_some_and(|arrival| arrival.starts_with(from))
            || self.departed(&to)
            || !self.paths.insert(to)
        {
            self.lose_paths();
            return;
        }
        if self.departures.len() == TOUCHED_CAP && !self.departures.contains(from) {
            self.departures.clear();
            self.lost_departures = true;
            self.lose_paths();
        } else {
            self.departures.insert(from.to_path_buf());
        }
    }

    fn move_existing(&mut self, from: &Path, to: PathBuf) {
        self.record(&to);
        if !self.uncertain
            && from != to
            && self.moved.len() < TOUCHED_CAP
            && !self.moved.contains_key(from)
        {
            self.moved.insert(from.to_path_buf(), to);
        }
    }

    fn evict_moved_subtree(&mut self, path: &Path) {
        let mut stale = Vec::new();
        for (src, _) in self.moved.range::<Path, _>((Included(path), Unbounded)) {
            #[cfg(test)]
            work_counts::record_moved_prefix_check();
            if !src.starts_with(path) {
                break;
            }
            stale.push(src.clone());
        }
        for src in stale {
            self.moved.remove(&src);
        }
    }

    pub(super) fn depart(&mut self, path: PathBuf) {
        if self.uncertain || self.lost_departures {
            return;
        }
        self.evict_moved_subtree(&path);
        if self
            .paths
            .range::<Path, _>((Included(path.as_path()), Unbounded))
            .next()
            .is_some_and(|arrival| arrival.starts_with(&path))
        {
            self.lose_paths();
        } else if self.departures.len() == TOUCHED_CAP && !self.departures.contains(&path) {
            self.departures.clear();
            self.lost_departures = true;
            if !self.paths.is_empty() {
                self.lose_paths();
            }
        } else {
            self.departures.insert(path);
        }
    }

    fn departed(&self, path: &Path) -> bool {
        self.lost_departures
            || path
                .ancestors()
                .any(|ancestor| self.departures.contains(ancestor))
    }

    pub(super) fn lose_paths(&mut self) {
        self.paths.clear();
        self.departures.clear();
        self.moved.clear();
        self.uncertain = true;
    }

    pub(super) fn merge(&mut self, other: Self) {
        self.moved.clear();
        if self.uncertain || other.uncertain || self.paths.iter().any(|path| other.departed(path)) {
            self.lose_paths();
            return;
        }
        self.lost_departures |= other.lost_departures;
        for path in other.paths {
            self.record(&path);
        }
        for path in other.departures {
            self.depart(path);
        }
        if self.lost_departures {
            self.departures.clear();
        }
    }

    fn local_path_allows_link_probe(mounts: &MountTable, path: &Path) -> bool {
        // NOFOLLOW on the link-count probe only protects the final component.
        let resolved = mounts.resolve_path(path);
        extclass::gvfs_class(&resolved).is_none()
            && !mounts
                .enclosing_raw(&resolved)
                .is_some_and(|entry| entry.stops_link_walk())
    }

    pub(super) fn resolve_links(&mut self, base: &Path) -> Option<Vec<PathBuf>> {
        if self.paths.is_empty() {
            return None;
        }
        let Ok(mounts) = iomount::mount_table() else {
            self.lose_paths();
            return None;
        };
        let mut missing = Vec::new();
        for rel in &self.paths {
            let path = base.join(rel);
            if !Self::local_path_allows_link_probe(&mounts, &path) {
                self.lose_paths();
                return None;
            }
            match statx::cached_link_count(&path) {
                Some(1) => {}
                None => missing.push(rel.clone()),
                Some(_) => {
                    self.lose_paths();
                    return None;
                }
            }
        }
        Some(missing)
    }

    pub(super) fn verify_single_links(base: &Path, paths: &[PathBuf]) -> bool {
        let Ok(mounts) = iomount::mount_table() else {
            return false;
        };
        paths.iter().all(|rel| {
            let path = base.join(rel);
            Self::local_path_allows_link_probe(&mounts, &path)
                && statx::cached_link_count(&path) == Some(1)
        })
    }

    fn contains_missing(missing: &[PathBuf], path: &Path) -> bool {
        missing
            .binary_search_by(|gone| {
                #[cfg(test)]
                work_counts::record_missing_cmp();
                gone.as_path().cmp(path)
            })
            .is_ok()
    }

    pub(super) fn check_departures(
        &mut self,
        pending: &Self,
        queue_uncertain: bool,
        missing: &[PathBuf],
    ) -> Vec<PathBuf> {
        debug_assert!(missing.windows(2).all(|pair| pair[0] < pair[1]));
        if queue_uncertain || pending.uncertain {
            self.lose_paths();
            return Vec::new();
        }
        let mut relocated = Vec::new();
        for path in &self.paths {
            if pending.paths.contains(path) {
                self.lose_paths();
                return Vec::new();
            }
            if pending.departed(path) {
                let Some(dst) = pending.moved.get(path) else {
                    self.lose_paths();
                    return Vec::new();
                };
                if self.paths.contains(dst) || self.departed(dst) || !pending.has_arrival(dst) {
                    self.lose_paths();
                    return Vec::new();
                }
                relocated.push(dst.clone());
            } else if Self::contains_missing(missing, path) {
                self.lose_paths();
                return Vec::new();
            }
        }
        relocated
    }

    pub(super) fn confirm_relocated(
        &mut self,
        pending: &Self,
        queue_uncertain: bool,
        relocated: &[PathBuf],
    ) {
        if queue_uncertain
            || pending.uncertain
            || relocated.iter().any(|dst| !pending.has_arrival(dst))
        {
            self.lose_paths();
        }
    }
}

#[cfg(test)]
mod work_counts {
    use std::cell::Cell;

    thread_local! {
        static MOVED_PREFIX_CHECKS: Cell<usize> = const { Cell::new(0) };
        static MISSING_CMPS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn record_moved_prefix_check() {
        MOVED_PREFIX_CHECKS.set(MOVED_PREFIX_CHECKS.get() + 1);
    }

    pub(super) fn record_missing_cmp() {
        MISSING_CMPS.set(MISSING_CMPS.get() + 1);
    }

    pub(super) fn take() -> (usize, usize) {
        (MOVED_PREFIX_CHECKS.replace(0), MISSING_CMPS.replace(0))
    }
}

#[cfg(test)]
#[path = "searchwatch_arrivals_tests.rs"]
mod tests;
