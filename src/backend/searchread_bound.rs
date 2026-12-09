use super::{read_interruptible, Directory, OpenDirectory, ReadOptions};
use crate::backend::iomount;
use std::collections::HashSet;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

// A cancelled caller may leave one syscall behind; another session must not start a second reader on that mount.
fn active_mounts() -> &'static Mutex<HashSet<PathBuf>> {
    static ACTIVE: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
    &ACTIVE
}

struct MountRead(PathBuf);

impl MountRead {
    fn take(dir: &Path, body: &str) -> Result<Option<Self>, crate::error::FleaError> {
        if !iomount::is_remote(dir, body) {
            return Ok(None);
        }
        let mount = iomount::mount_key(dir, body);
        if !active_mounts()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(mount.clone())
        {
            return Err(crate::error::FleaError {
                where_: "search".to_string(),
                path: dir.to_string_lossy().into_owned(),
                msg: format!("{} is not responding.", mount.display()),
            });
        }
        Ok(Some(Self(mount)))
    }
}

impl Drop for MountRead {
    fn drop(&mut self) {
        active_mounts()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.0);
    }
}

// An abandoned remote reader stops before its next entry when its blocked syscall returns.
pub(in crate::backend) fn bounded(
    dir: &Path,
    body: &str,
    options: ReadOptions,
) -> Result<std::io::Result<Directory>, crate::error::FleaError> {
    bounded_opened(
        dir,
        body,
        options,
        || false,
        |_| {},
        |_| {
            Ok(OpenDirectory::Read {
                watch_failed: false,
            })
        },
    )
}

#[cfg(test)]
pub(in crate::backend) fn bounded_observed(
    dir: &Path,
    body: &str,
    follow: bool,
    stop: impl Fn() -> bool + Send + 'static,
    progress: impl FnMut(usize) + Send + 'static,
) -> Result<std::io::Result<Directory>, crate::error::FleaError> {
    let options = ReadOptions {
        follow,
        ..ReadOptions::default()
    };
    bounded_opened(dir, body, options, stop, progress, |_| {
        Ok(OpenDirectory::Read {
            watch_failed: false,
        })
    })
}

pub(in crate::backend) fn bounded_opened(
    dir: &Path,
    body: &str,
    options: ReadOptions,
    stop: impl Fn() -> bool + Send + 'static,
    progress: impl FnMut(usize) + Send + 'static,
    opened: impl FnOnce(&File) -> std::io::Result<OpenDirectory> + Send + 'static,
) -> Result<std::io::Result<Directory>, crate::error::FleaError> {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let lease = MountRead::take(dir, body)?;
    let abandoned = Arc::new(AtomicBool::new(false));
    let worker = Arc::clone(&abandoned);
    let owned = dir.to_path_buf();
    let result = iomount::call(dir, body, "search", move || {
        let _lease = lease;
        read_interruptible(
            &owned,
            options,
            || stop() || worker.load(Ordering::Acquire),
            progress,
            opened,
        )
    });
    abandoned.store(true, Ordering::Release);
    result
}
