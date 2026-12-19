// Mount classification and the serial remote lane; a refused mount is not retried by its siblings.
use super::{
    searchread::{Directory, OpenDirectory, ReadOptions},
    searchwalk::WalkProbes,
};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{atomic::Ordering, Arc, Mutex};

// A directory's remote mount key, None when it is local.
pub(super) type Class = Option<PathBuf>;

type DirectoryIds = HashSet<(u64, u64)>;

pub(super) struct Reader<'a> {
    body: &'a str,
    folder_links: bool,
    mounts: Vec<(PathBuf, String)>,
    // Every mount point, sorted by component, so a walk finds a boundary without scanning the table.
    points: Vec<PathBuf>,
    autofs_maps: HashSet<PathBuf>,
    real_mounts: Vec<PathBuf>,
    remote: Mutex<HashSet<PathBuf>>,
    virtual_mounts: HashSet<PathBuf>,
    visited: Arc<Mutex<DirectoryIds>>,
    // Full classifications, each a gvfs check and a scan of the mount table.
    #[cfg(test)]
    pub(super) classified: std::sync::atomic::AtomicUsize,
}

impl<'a> Reader<'a> {
    pub(super) fn new(body: &'a str) -> Self {
        let mounts = super::mountinfo::mounts_in(body);
        // Later entries replace covered mounts at the same path, matching mountinfo::enclosing.
        let kinds: BTreeMap<_, _> = mounts
            .iter()
            .map(|(point, kind)| (point, kind.as_str()))
            .collect();
        let points = kinds.keys().map(|&point| point.clone()).collect();
        let mut autofs_maps = HashSet::new();
        let mut real_mounts = Vec::new();
        let mut virtual_mounts = HashSet::new();
        for (point, kind) in kinds {
            if kind == "autofs" {
                autofs_maps.insert(point.clone());
            } else if is_virtual(kind) {
                virtual_mounts.insert(point.clone());
            } else {
                real_mounts.push(point.clone());
            }
        }
        Self {
            body,
            folder_links: false,
            mounts,
            points,
            autofs_maps,
            real_mounts,
            virtual_mounts,
            remote: Mutex::new(HashSet::new()),
            visited: Arc::default(),
            #[cfg(test)]
            classified: Default::default(),
        }
    }

    pub(super) fn with_folder_links(mut self, enabled: bool) -> Self {
        self.folder_links = enabled;
        self
    }

    pub(super) fn folder_links(&self) -> bool {
        self.folder_links
    }

    pub(super) fn is_autofs(&self, dir: &Path) -> bool {
        super::mountinfo::enclosing(dir, &self.mounts).is_some_and(|(_, kind)| kind == "autofs")
    }

    pub(super) fn with_refreshed_mounts(self, body: &str) -> Reader<'_> {
        Reader {
            visited: self.visited,
            folder_links: self.folder_links,
            ..Reader::new(body)
        }
    }

    pub(super) fn skip_mount(&self, dir: &Path) -> bool {
        if self.virtual_mounts.contains(dir) {
            return true;
        }
        if !self.autofs_maps.iter().any(|point| dir.starts_with(point)) {
            return false;
        }
        let owner = dir.ancestors().find(|path| self.is_mount_point(path));
        if !owner.is_some_and(|point| self.autofs_maps.contains(point)) {
            return false;
        }
        // Component order puts a mount's descendants together, so only the first candidate can qualify.
        let first = self
            .real_mounts
            .partition_point(|point| point.as_path() < dir);
        !self
            .real_mounts
            .get(first)
            .is_some_and(|point| point.starts_with(dir))
    }

    // A child read from its parent's listing has its parent's class unless a mount or a gvfs share starts at it.
    pub(super) fn class(&self, dir: &Path, parent: Option<&Class>) -> Class {
        match parent {
            Some(parent) if !self.boundary(dir) => parent.clone(),
            _ => self.remote_mount(dir),
        }
    }

    // Only a mount point can change the deepest enclosing mount of a one-name child, and only a text holding "gvfs" can name a share.
    fn boundary(&self, dir: &Path) -> bool {
        self.is_mount_point(dir)
            || dir
                .as_os_str()
                .as_bytes()
                .windows(4)
                .any(|part| part == b"gvfs")
    }

    fn is_mount_point(&self, dir: &Path) -> bool {
        self.points
            .binary_search_by(|point| point.as_path().cmp(dir))
            .is_ok()
    }

    fn remote_mount(&self, dir: &Path) -> Option<PathBuf> {
        #[cfg(test)]
        self.classified.fetch_add(1, Ordering::Relaxed);
        if super::extclass::gvfs_class(dir).is_some() {
            return Some(super::iomount::mount_key(dir, self.body));
        }
        super::mountinfo::enclosing(dir, &self.mounts)
            .filter(|(_, kind)| super::netfs::can_wedge(kind))
            .map(|(mount, _)| mount.clone())
    }

    #[cfg(test)]
    pub(super) fn is_remote(&self, dir: &Path) -> bool {
        self.remote_mount(dir).is_some()
    }

    #[cfg(test)]
    pub(super) fn read(
        &self,
        dir: &Path,
        follow: bool,
        force_bound: bool,
        probes: &WalkProbes,
    ) -> std::io::Result<Directory> {
        let options = ReadOptions {
            follow,
            ..ReadOptions::default()
        };
        self.read_classed(
            dir,
            self.remote_mount(dir),
            options,
            force_bound,
            probes,
            || false,
        )
    }

    pub(super) fn open_local(&self, dir: &Path, follow: bool) -> std::io::Result<Option<File>> {
        let file = super::searchread::open_path(dir, follow)?;
        Ok(visit(&self.visited, &file)?.then_some(file))
    }

    pub(super) fn read_classed(
        &self,
        dir: &Path,
        mount: Class,
        options: ReadOptions,
        force_bound: bool,
        probes: &WalkProbes,
        watch_failed: impl FnOnce() -> bool + Send + 'static,
    ) -> std::io::Result<Directory> {
        let cancel = Arc::clone(&probes.cancel);
        #[cfg(test)]
        let hold = Arc::clone(&probes.read_hold);
        #[cfg(test)]
        let held_dir = dir.to_path_buf();
        let progress = move |_count| {
            #[cfg(test)]
            super::searchwalkhold::hold_read_if_due(&hold, &held_dir, _count);
        };
        let visited = Arc::clone(&self.visited);
        let opened = move |dir: &File| {
            if !visit(&visited, dir)? {
                return Ok(OpenDirectory::Skip);
            }
            Ok(OpenDirectory::Read {
                watch_failed: watch_failed(),
            })
        };
        if mount.is_none() && !force_bound {
            return super::searchread::read_interruptible(
                dir,
                options,
                || cancel.load(Ordering::Relaxed),
                progress,
                opened,
            );
        }
        let mut refused = self.remote.lock().unwrap();
        if cancel.load(Ordering::Relaxed) {
            return super::searchread::read_interruptible(dir, options, || true, |_| {}, opened);
        }
        if mount.as_ref().is_some_and(|mount| refused.contains(mount)) {
            return Err(std::io::Error::other("the mount did not answer this walk"));
        }
        #[cfg(test)]
        probes.remote_reads.fetch_add(1, Ordering::Relaxed);
        let result = super::searchread::bounded_opened(
            dir,
            self.body,
            options,
            move || cancel.load(Ordering::Relaxed),
            progress,
            opened,
        );
        match result {
            Ok(read) => read,
            Err(error) => {
                if let Some(mount) = mount {
                    refused.insert(mount);
                }
                Err(std::io::Error::other(error.msg))
            }
        }
    }
}

fn is_virtual(kind: &str) -> bool {
    matches!(
        kind,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "bpf"
            | "tracefs"
            | "debugfs"
            | "securityfs"
            | "configfs"
            | "efivarfs"
            | "hugetlbfs"
            | "mqueue"
            | "autofs"
            | "rpc_pipefs"
    )
}

fn visit(visited: &Mutex<DirectoryIds>, dir: &File) -> std::io::Result<bool> {
    // Metadata comes from the open directory descriptor, so no pathname or automount is followed.
    let identity = match super::dirsize::stat::of(dir) {
        Some(entry) => (entry.dev, entry.ino),
        None => {
            let metadata = dir.metadata()?;
            (metadata.dev(), metadata.ino())
        }
    };
    Ok(visited.lock().unwrap().insert(identity))
}
