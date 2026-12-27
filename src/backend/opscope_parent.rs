use super::walk::{FileId, Local};
use libc::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
use std::fs::{File, Metadata, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(crate) const CHANGED: &str = "the destination directory changed";

pub(crate) enum Admission {
    Local(Parent),
    Remote,
}

impl Admission {
    pub(crate) fn path<'a>(&'a self, spelling: &'a Path) -> Result<&'a Path, ()> {
        match self {
            Self::Local(parent) => parent.path(spelling),
            Self::Remote => Ok(spelling),
        }
    }

    pub(crate) fn held(&self) -> Option<&Parent> {
        match self {
            Self::Local(parent) => Some(parent),
            Self::Remote => None,
        }
    }
}

pub(crate) struct Parent {
    _file: File,
    id: FileId,
    descriptor: PathBuf,
}

impl Parent {
    pub(super) fn hold(local: &Local<'_>) -> Result<Self, ()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH | O_DIRECTORY | O_NOFOLLOW)
            .open(&local.canon)
            .map_err(|_| ())?;
        let id = dir_id(file.metadata()).ok_or(())?;
        if id != local.id {
            return Err(());
        }
        let descriptor = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        Ok(Self { _file: file, id, descriptor })
    }

    // Check the requested spelling again, then address every write through the held directory.
    pub(crate) fn path(&self, spelling: &Path) -> Result<&Path, ()> {
        if dir_id(spelling.metadata()) != Some(self.id)
            || dir_id(self.descriptor.metadata()) != Some(self.id)
        {
            return Err(());
        }
        Ok(&self.descriptor)
    }
}

fn dir_id(meta: std::io::Result<Metadata>) -> Option<FileId> {
    let meta = meta.ok()?;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}
