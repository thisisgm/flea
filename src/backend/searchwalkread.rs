// Mount classification and the serial remote lane; a refused mount is not retried by its siblings.
use super::{
    searchread::{Directory, OpenDirectory, ReadOptions},
    searchwalk::WalkProbes,
};
use flea::bytename::ExactText as _;
use foldhash::{HashSet, HashSetExt};
use memchr::memmem::Finder;
use std::collections::{BTreeMap, HashMap, HashSet as StdHashSet};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, PoisonError,
};

// A directory's remote mount key and whether it belongs to a GVFS bridge, None when local.
pub(super) type Class = Option<(PathBuf, bool)>;

type DirectoryIds = HashSet<(u64, u64)>;

pub(super) struct Reader<'a> {
    body: &'a str,
    gvfs: Finder<'static>,
    mounts: Vec<(PathBuf, String)>,
    // Every mount point, sorted by component, so a walk finds a boundary without scanning the table.
    points: Vec<PathBuf>,
    autofs_maps: HashSet<PathBuf>,
    real_mounts: Vec<PathBuf>,
    gvfs_roots: Vec<String>,
    remote: Mutex<StdHashSet<PathBuf>>,
    gvfs_refused: Mutex<HashMap<PathBuf, Arc<AtomicBool>>>,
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
        let gvfs_roots = flea::gvfs_paths::roots_from_mountinfo(body);
        Self {
            body,
            gvfs: Finder::new(b"gvfs"),
            mounts,
            points,
            autofs_maps,
            real_mounts,
            gvfs_roots,
            virtual_mounts,
            remote: Mutex::new(StdHashSet::new()),
            gvfs_refused: Mutex::new(HashMap::new()),
            visited: Arc::default(),
            #[cfg(test)]
            classified: Default::default(),
        }
    }

    pub(super) fn is_autofs(&self, dir: &Path) -> bool {
        let resolved = super::mountinfo::resolve_in_mounts(dir, &self.mounts);
        super::mountinfo::enclosing(&resolved, &self.mounts).is_some_and(|(_, kind)| flea::mount_table::is_autofs(kind))
    }

    pub(super) fn with_refreshed_mounts(self, body: &str) -> Reader<'_> {
        Reader {
            visited: self.visited,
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
        self.is_mount_point(dir) || self.gvfs.find(dir.as_os_str().as_bytes()).is_some()
    }

    fn is_mount_point(&self, dir: &Path) -> bool {
        self.points
            .binary_search_by(|point| point.as_path().cmp(dir))
            .is_ok()
    }

    pub(super) fn is_gvfs(&self, dir: &Path) -> bool {
        self.remote_mount(dir).is_some_and(|(_, gvfs)| gvfs)
    }

    fn remote_mount(&self, dir: &Path) -> Class {
        #[cfg(test)]
        self.classified.fetch_add(1, Ordering::Relaxed);
        if super::extclass::gvfs_class(dir).is_some() {
            return Some((super::iomount::mount_key(dir, self.body), true));
        }
        if !self.gvfs_roots.is_empty()
            && let Some((root, rel)) = flea::gvfs_paths::split_in(&dir.exact_text(), &self.gvfs_roots)
        {
            let key = rel.split('/').next().filter(|n| !n.is_empty())
                .map(|n| flea::bytename::exact(format!("{root}{n}")))
                .unwrap_or_else(|| super::iomount::mount_key(dir, self.body));
            return Some((key, true));
        }
        let resolved = super::mountinfo::resolve_in_mounts(dir, &self.mounts);
        if super::extclass::gvfs_class(&resolved).is_some() {
            return Some((super::iomount::mount_key(&resolved, self.body), false));
        }
        super::mountinfo::enclosing(&resolved, &self.mounts)
            .filter(|(_, kind)| super::netfs::can_wedge(kind))
            .map(|(mount, _)| (mount.clone(), false))
    }

    fn gvfs_refused_flag(&self, mount: &Path) -> Arc<AtomicBool> {
        let mut flags = self
            .gvfs_refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(flags.entry(mount.to_path_buf()).or_default())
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
        let options = ReadOptions { follow };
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
        if let Some((key, true)) = mount.as_ref()
            && let Some(result) = self.read_gvfs_mount(dir, key, probes)
        {
            return result.map(|mut read| {
                read.watch_failed = watch_failed();
                read
            });
        }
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
        let mut refused = self.remote.lock().unwrap_or_else(PoisonError::into_inner);
        if cancel.load(Ordering::Relaxed) {
            return super::searchread::read_interruptible(dir, options, || true, |_| {}, opened);
        }
        if mount
            .as_ref()
            .is_some_and(|(key, _)| refused.contains(key))
        {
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
                if let Some((key, gvfs)) = mount {
                    if gvfs {
                        self.gvfs_refused_flag(&key).store(true, Ordering::Release);
                    }
                    refused.insert(key);
                }
                Err(std::io::Error::other(error.msg))
            }
        }
    }

    fn read_gvfs_mount(
        &self,
        dir: &Path,
        mount: &Path,
        probes: &WalkProbes,
    ) -> Option<std::io::Result<Directory>> {
        let cancel = Arc::clone(&probes.cancel);
        let refused = self.gvfs_refused_flag(mount);
        if cancel.load(Ordering::Relaxed) {
            let mut out = Directory::default();
            out.partial = Some("cancelled");
            return Some(Ok(out));
        }
        if refused.load(Ordering::Acquire) {
            return Some(Err(std::io::Error::other(
                "the mount did not answer this walk",
            )));
        }
        #[cfg(test)]
        probes.remote_reads.fetch_add(1, Ordering::Relaxed);
        let (gio, timeout, stop) = (probes.gio_bin(), probes.gio_timeout(), Arc::clone(&refused));
        let user_cancel = Arc::clone(&cancel);
        match super::searchread::gvfs::read_gvfs_deadline(
            dir,
            self.body,
            &gio,
            timeout,
            None,
            move || user_cancel.load(Ordering::Relaxed) || stop.load(Ordering::Acquire),
        ) {
            super::searchread::gvfs::GvfsRead::Done(read) => {
                if read.partial == Some("cancelled")
                    && !cancel.load(Ordering::Relaxed)
                    && refused.load(Ordering::Acquire)
                {
                    return Some(Err(std::io::Error::other(
                        "the mount did not answer this walk",
                    )));
                }
                Some(Ok(read))
            }
            super::searchread::gvfs::GvfsRead::Fallback => None,
            super::searchread::gvfs::GvfsRead::TimedOut(err) => {
                refused.store(true, Ordering::Release);
                Some(Err(err))
            }
            super::searchread::gvfs::GvfsRead::Failed(err) => Some(Err(err)),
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
