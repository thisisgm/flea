// The folder a remote restore puts an item back into: walked and created one component at a time, never through a link.
use super::locations;
use super::sshfs::{is_transport_error, transport_message};
use super::sshfs_restore::{RestoreSignals, RESTORE_TIMED_OUT, SYMLINK_REFUSED};
use std::ffi::OsStr;
use std::fs::{DirBuilder, File};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path};
use std::sync::atomic::Ordering;

fn is_symlink_or_notdir(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR))
}

// Walks existing parent components with O_NOFOLLOW | O_DIRECTORY (O_RDONLY on leaf to warm NFS ACCESS) and records st_dev.
pub(super) fn walk_existing_parents(
    volume: &File,
    parents: &[&OsStr],
    signals: &RestoreSignals<'_>,
) -> Result<(File, Vec<u64>, usize), String> {
    let mut current = volume
        .try_clone()
        .map_err(|e| crate::error::from_io("undo", "", &e).msg)?;
    let mut devs = Vec::with_capacity(parents.len());
    for (idx, comp) in parents.iter().enumerate() {
        if signals.cancelled.load(Ordering::Acquire) {
            return Err(RESTORE_TIMED_OUT.into());
        }
        let next = locations::fd_path(&current).join(comp);
        let opened = if idx + 1 == parents.len() {
            locations::open_dir_read_nofollow(&next)
        } else {
            locations::open_dir_nofollow(&next)
        };
        let (dir, dev) = match opened {
            Ok(pair) => {
                (signals.answered)();
                pair
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                (signals.answered)();
                return Ok((current, devs, idx));
            }
            Err(e) if is_symlink_or_notdir(&e) => return Err(SYMLINK_REFUSED.into()),
            Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
            Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
        };
        devs.push(dev);
        current = dir;
    }
    Ok((current, devs, parents.len()))
}

pub(super) fn create_missing_parents(
    mut current: File,
    expected_dev: u64,
    remaining: &[&OsStr],
    signals: &RestoreSignals<'_>,
) -> Result<File, String> {
    for comp in remaining {
        if signals.cancelled.load(Ordering::Acquire) {
            return Err(RESTORE_TIMED_OUT.into());
        }
        let next = locations::fd_path(&current).join(comp);
        match DirBuilder::new().mode(0o755).create(&next) {
            Ok(()) => (signals.answered)(),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (signals.answered)(),
            Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
            Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
        }
        let (dir, dev) = match locations::open_dir_nofollow(&next) {
            Ok(pair) => {
                (signals.answered)();
                pair
            }
            Err(e) if is_symlink_or_notdir(&e) => return Err(SYMLINK_REFUSED.into()),
            Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
            Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
        };
        if dev != expected_dev {
            return Err(SYMLINK_REFUSED.into());
        }
        current = dir;
    }
    Ok(current)
}

pub(super) fn split_relative_components(rel: &Path) -> Option<(Vec<&OsStr>, &OsStr)> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(name) => parts.push(name),
            _ => return None,
        }
    }
    let leaf = parts.pop()?;
    Some((parts, leaf))
}
