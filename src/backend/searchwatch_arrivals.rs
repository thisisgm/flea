use super::super::{extclass, iomount, searchrowcache::ROW_CAP, statx};
use std::collections::BTreeSet;
use std::ops::Bound::{Included, Unbounded};
use std::path::{Path, PathBuf};

// Row reasons can be overwritten by later events. Keep name continuity independently.
#[derive(Default)]
pub(in crate::backend) struct FileArrivals {
    paths: BTreeSet<PathBuf>,
    departures: BTreeSet<PathBuf>,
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

    pub(super) fn record(&mut self, path: &Path) {
        if self.uncertain {
            return;
        }
        if self.paths.len() == ROW_CAP || self.departed(path) || !self.paths.insert(path.to_path_buf()) {
            self.lose_paths();
        }
    }

    pub(super) fn depart(&mut self, path: PathBuf) {
        if self.uncertain || self.lost_departures {
            return;
        }
        if self.paths.range::<Path, _>((Included(path.as_path()), Unbounded))
            .next().is_some_and(|arrival| arrival.starts_with(&path))
        {
            self.lose_paths();
        } else if self.departures.len() == ROW_CAP && !self.departures.contains(&path) {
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
        self.lost_departures || path.ancestors().any(|ancestor| self.departures.contains(ancestor))
    }

    fn lose_paths(&mut self) {
        self.paths.clear();
        self.departures.clear();
        self.uncertain = true;
    }

    pub(super) fn merge(&mut self, other: Self) {
        if self.uncertain || other.uncertain
            || self.paths.iter().any(|path| other.departed(path))
        {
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

    pub(super) fn resolve_links(&mut self, base: &Path) -> bool {
        if self.paths.is_empty() {
            return false;
        }
        let Ok(mounts) = iomount::mount_table() else {
            self.lose_paths();
            return false;
        };
        if self.paths.iter().any(|rel| {
            let path = base.join(rel);
            // NOFOLLOW on the link-count probe only protects the final component.
            let resolved = mounts.resolve_path(&path);
            extclass::gvfs_class(&resolved).is_some()
                || mounts.enclosing_raw(&resolved).is_some_and(|entry| entry.stops_link_walk())
                || statx::cached_link_count(&path) != Some(1)
        }) {
            self.lose_paths();
        }
        !self.paths.is_empty()
    }

    pub(super) fn check_departures(&mut self, pending: &Self, queue_uncertain: bool) {
        if queue_uncertain || pending.uncertain
            || self.paths.iter().any(|path| pending.paths.contains(path) || pending.departed(path))
        {
            self.lose_paths();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    fn arrival_under_replaced_parent_skips_statx(fstype: &str) {
        let dir = TestDir::new("arrival-remote-parent");
        let local = dir.dir("noise");
        let remote = dir.dir("remote");
        dir.isolated_file("noise/other", "local");
        dir.isolated_file("remote/other", "remote");
        let rel = Path::new("noise/other");
        let body = format!(
            "1 0 8:1 / / rw - ext4 /dev/root rw\n2 1 0:41 / {} rw - {fstype} none rw\n",
            remote.display(),
        );
        let _mounts = iomount::test_hold_body(body);
        let mut arrival = FileArrivals::default();
        arrival.record(rel);
        std::fs::rename(&local, dir.join("parked")).unwrap();
        std::os::unix::fs::symlink(remote, local).unwrap();

        let calls = statx::calls::watch(dir.path());
        let resolved = arrival.resolve_links(dir.path());
        assert!(calls.for_name("noise/other").is_empty());
        assert!(!resolved);
        assert!(arrival.may_link());
    }

    #[test]
    fn arrival_under_replaced_parent_skips_autofs_statx() {
        arrival_under_replaced_parent_skips_statx("autofs");
    }

    #[test]
    fn arrival_under_replaced_parent_skips_remote_statx() {
        arrival_under_replaced_parent_skips_statx("fuse.sshfs");
        let dir = TestDir::new("arrival-mount-table-failure");
        dir.isolated_file("other", "local");
        let calls = statx::calls::watch(dir.path());
        let mut no_mount_table = FileArrivals::default();
        no_mount_table.record(Path::new("other"));
        iomount::with_mountinfo_failure(|| assert!(!no_mount_table.resolve_links(dir.path())));
        assert!(no_mount_table.may_link());
        assert!(calls.for_name("other").is_empty());
    }
}
