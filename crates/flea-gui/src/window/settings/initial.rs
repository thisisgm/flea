//! The settings read used to draw frame one, with a stamp to cover watcher installation.
use super::store::{Landed, Worker};
use flea::{jsondoc::Json, uistore::Store};
use std::path::Path;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    nanos: i64,
    ctime: i64,
    ctime_nanos: i64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    #[cfg(unix)]
    {
        Some(Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: meta.mtime(),
            nanos: meta.mtime_nsec(),
            ctime: meta.ctime(),
            ctime_nanos: meta.ctime_nsec(),
        })
    }
    #[cfg(not(unix))]
    {
        let d = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .unwrap_or_default();
        Some(Stamp {
            dev: 0,
            ino: 0,
            len: meta.len(),
            mtime: d.as_secs() as i64,
            nanos: d.subsec_nanos() as i64,
            ctime: 0,
            ctime_nanos: 0,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Initial {
    stamp: Option<Stamp>,
    pub(super) unreadable: bool,
}

impl Initial {
    pub(crate) fn read(store: &Store) -> (Json, Self) {
        let stamp = stamp(store.file());
        let (data, unreadable) = store.read_checked();
        (data, Self { stamp, unreadable })
    }

    pub(super) fn is_current(&self, path: &Path) -> bool {
        self.stamp == stamp(path)
    }

    pub(super) fn exists(&self) -> bool {
        self.stamp.is_some()
    }
}

/// The window's settings worker, which skips its first read while the file still matches `initial`.
pub(super) fn worker(initial: Option<Initial>) -> Option<(Worker, Landed)> {
    Worker::seeded(Store::user().ok()?, initial).ok()
}
