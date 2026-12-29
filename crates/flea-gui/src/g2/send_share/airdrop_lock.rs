use std::fs::{DirBuilder, File, OpenOptions};
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

#[cfg(unix)]
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}

pub(crate) struct Lock {
    pub(super) file: File,
}

impl Lock {
    pub(super) fn new(file: File) -> Self {
        Self { file }
    }
}

pub(super) fn open(dir: &Path, name: &str) -> Option<Lock> {
    let mut db = DirBuilder::new();
    db.recursive(true);
    #[cfg(unix)]
    db.mode(0o700);
    let opened = db.create(dir).and_then(|()| {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        opts.mode(0o600);
        opts.open(dir.join(name))
    });
    opened
        .inspect_err(|error| eprintln!("flea: AirDrop keeps to this window: {error}"))
        .ok()
        .map(Lock::new)
}

#[cfg(unix)]
pub(super) fn try_flock(file: &Lock, operation: i32) -> bool {
    // SAFETY: flock takes the open file's descriptor and an operation; the lock lives as long as the File.
    unsafe { flock(file.as_raw_fd(), operation | super::LOCK_NB) == 0 }
}

#[cfg(not(unix))]
pub(super) fn try_flock(_file: &Lock, _operation: i32) -> bool {
    true
}

#[cfg(unix)]
impl AsRawFd for Lock {
    fn as_raw_fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        #[cfg(unix)]
        // A fork may retain the file description after this owner closes its descriptor.
        if !try_flock(self, super::LOCK_UN) {
            eprintln!(
                "flea: AirDrop could not release its lock: {}",
                std::io::Error::last_os_error()
            );
        }
    }
}
