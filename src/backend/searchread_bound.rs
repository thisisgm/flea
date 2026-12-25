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

#[cfg(test)]
thread_local! {
    static TEST_GVFS_BUDGET: std::cell::Cell<Option<std::time::Duration>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::backend) fn set_test_gvfs_budget(budget: Option<std::time::Duration>) {
    TEST_GVFS_BUDGET.with(|slot| slot.set(budget));
}

pub(in crate::backend) fn gvfs_budget() -> std::time::Duration {
    #[cfg(test)]
    if let Some(budget) = TEST_GVFS_BUDGET.with(|slot| slot.get()) {
        return budget;
    }
    iomount::CALL_DEADLINE
}

// An abandoned remote reader stops before its next entry when its blocked syscall returns.
pub(in crate::backend) fn bounded(
    dir: &Path,
    body: &str,
    options: ReadOptions,
) -> Result<std::io::Result<Directory>, crate::error::FleaError> {
    bounded_with(
        dir,
        body,
        options,
        &super::super::gvfslist::gio_bin(),
        gvfs_budget(),
    )
}

pub(in crate::backend) fn bounded_with(
    dir: &Path,
    body: &str,
    options: ReadOptions,
    gio: &str,
    budget: std::time::Duration,
) -> Result<std::io::Result<Directory>, crate::error::FleaError> {
    if super::gvfs::gvfs_class_in(dir, body).is_some() {
        let deadline = std::time::Instant::now() + budget;
        match super::gvfs::read_gvfs_deadline(dir, body, gio, budget, Some(deadline), || false) {
            super::gvfs::GvfsRead::Done(read) => return Ok(Ok(read)),
            super::gvfs::GvfsRead::TimedOut(err) => {
                return Err(crate::error::FleaError {
                    where_: "search".to_string(),
                    path: dir.to_string_lossy().into_owned(),
                    msg: err.to_string(),
                });
            }
            super::gvfs::GvfsRead::Failed(err) => return Ok(Err(err)),
            super::gvfs::GvfsRead::Fallback => {
                if std::time::Instant::now() >= deadline {
                    let mount = iomount::mount_key(dir, body);
                    return Err(crate::error::FleaError {
                        where_: "search".to_string(),
                        path: dir.to_string_lossy().into_owned(),
                        msg: format!("{} is not responding.", mount.display()),
                    });
                }
            }
        }
    }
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
    let options = ReadOptions { follow };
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
