use std::fs::{File, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(crate) struct Source<'a> {
    named: &'a Path,
    pub abs: PathBuf,
    before: Metadata,
}

impl<'a> Source<'a> {
    pub fn capture(named: &'a Path, mtime: i64) -> Option<Self> {
        let abs = named.canonicalize().ok()?;
        let before = abs.metadata().ok()?;
        (before.is_file() && before.mtime() == mtime).then_some(Self { named, abs, before })
    }

    pub(in crate::backend) fn named(&self) -> &Path {
        self.named
    }

    pub fn version(&self) -> String {
        version(&self.before)
    }

    fn matches(&self, after: &Metadata) -> bool {
        crate::backend::model3dcache::same(&self.before, after)
            && self.before.ctime() == after.ctime()
            && self.before.ctime_nsec() == after.ctime_nsec()
    }

    pub fn opened(&self, file: &File) -> bool {
        file.metadata().is_ok_and(|meta| self.matches(&meta))
    }

    pub fn current(&self) -> bool {
        self.named.metadata().is_ok_and(|meta| self.matches(&meta))
    }
}

// A bwrap bind retains the device and inode of the source the worker actually opens.
pub(super) fn version(meta: &Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec()
    )
}
