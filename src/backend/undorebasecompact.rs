// Compact interned path storage and single-or-many slot lists for recreated redo items.
use crate::backend::opsreq::destdir::spelled;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) fn split_path(path: &Path) -> (&Path, &OsStr) {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => (parent, name),
        _ => (path, OsStr::new("")),
    }
}

// Shares parent directories across many files (e.g., 300k-file lists) without duplicating full path prefixes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CompactPath {
    pub(super) dir: Arc<Path>,
    pub(super) name: Arc<OsStr>,
}

impl CompactPath {
    pub(crate) fn from_path(path: &Path) -> Self {
        let path = spelled(path);
        let (dir, name) = split_path(&path);
        Self {
            dir: Arc::from(dir),
            name: Arc::from(name),
        }
    }
    pub(crate) fn dir(&self) -> &Arc<Path> {
        &self.dir
    }
    pub(crate) fn name(&self) -> &Arc<OsStr> {
        &self.name
    }
}

impl From<&Path> for CompactPath {
    fn from(path: &Path) -> Self {
        Self::from_path(path)
    }
}

impl From<PathBuf> for CompactPath {
    fn from(path: PathBuf) -> Self {
        Self::from_path(&path)
    }
}

#[derive(Default)]
pub(crate) struct PathPool {
    dirs: HashSet<Arc<Path>>,
}

impl PathPool {
    pub(crate) fn intern(&mut self, path: &Path) -> CompactPath {
        let path = spelled(path);
        let (dir, name) = split_path(&path);
        let dir = match self.dirs.get(dir) {
            Some(shared) => Arc::clone(shared),
            None => {
                let shared: Arc<Path> = Arc::from(dir);
                self.dirs.insert(Arc::clone(&shared));
                shared
            }
        };
        CompactPath {
            dir,
            name: Arc::from(name),
        }
    }
}

// Avoids any heap allocation for the common case of one recreated pair per path, with amortized O(1) growth.
#[derive(Clone)]
pub(super) enum Slots {
    One(usize),
    Many(Vec<usize>),
}

impl Slots {
    pub(super) fn last(&self) -> Option<usize> {
        match self {
            Self::One(index) => Some(*index),
            Self::Many(list) => list.last().copied(),
        }
    }
    pub(super) fn push(&mut self, index: usize) {
        match self {
            Self::One(first) => *self = Self::Many(vec![*first, index]),
            Self::Many(list) => list.push(index),
        }
    }
    pub(super) fn as_slice(&self) -> &[usize] {
        match self {
            Self::One(index) => std::slice::from_ref(index),
            Self::Many(list) => list,
        }
    }
}
