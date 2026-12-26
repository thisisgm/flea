// Silence-bounded, symlink-safe in-process restore for sshfs and kernel NFS topdir Trash entries.
use super::restore_parent::{
    create_missing_parents, split_relative_components, walk_existing_parents,
};
use super::restore_record::{claim_record, finish_claim, read_record};
use super::sshfs::{is_transport_error, transport_message};
use super::{info_name, locations};
pub(super) use super::sshfs_restore_entry::{lexical_inside_mount, restore_sshfs};
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::undo::ItemIdentity;
use std::ffi::OsStr;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use {super::sshfs::run_bounded_cancellable, std::{path::PathBuf, sync::Arc, time::Duration}};

pub(super) const RESTORE_TIMED_OUT: &str = "The Trash took too long to answer";
pub(super) const SYMLINK_REFUSED: &str =
    "a folder on the path is a symbolic link, so undo refused to restore there";
pub(super) const VERIFY_FAILED: &str = "the Trash entry could not be verified";
const ENTRY_CHANGED: &str = "the Trash entry changed, so undo left it in the Trash";
const ENTRY_STRANDED: &str =
    "the Trash entry changed and could not go back to the Trash, so it is at the original location";

// Why one restore failed. `unknown` means the item may be back all the same; `msg` leaves that to whoever words the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RestoreError {
    pub(super) msg: String,
    pub(super) unknown: bool,
}

impl<T: Into<String>> From<T> for RestoreError {
    fn from(msg: T) -> Self {
        Self {
            msg: msg.into(),
            unknown: false,
        }
    }
}

impl RestoreError {
    pub(super) fn unknown(msg: impl Into<String>) -> Self {
        Self {
            msg: msg.into(),
            unknown: true,
        }
    }

    // The whole answer when this item is the only one.
    pub(super) fn alone(self) -> String {
        if self.unknown {
            format!("{}; whether the item was restored is unknown", self.msg)
        } else {
            self.msg
        }
    }
}

pub(super) struct RestoreSignals<'a> {
    pub(super) answered: &'a (dyn Fn() + Sync),
    pub(super) cancelled: &'a AtomicBool,
    pub(super) rename_started: &'a AtomicBool,
}

pub(super) enum TargetTrash<'a> {
    Ready(&'a locations::Location),
    Pending(&'a locations::PendingLocation),
    // The held folder, and how many folders below it the item was in.
    Held(&'a locations::PendingLocation, &'a File, usize),
}

impl<'a> TargetTrash<'a> {
    fn handles(&self) -> (&Path, &Path, &File, &File, &File) {
        match self {
            Self::Ready(l) => (&l.top, &l.root, &l.volume, &l.files, &l.info),
            Self::Pending(p) | Self::Held(p, ..) => (&p.top, &p.root, &p.volume, &p.files, &p.info),
        }
    }
}

fn inspect_payload(path: &Path) -> Result<(ItemIdentity, bool), String> {
    match path.symlink_metadata() {
        Ok(meta) => Ok((
            ItemIdentity::record(&meta),
            meta.is_file() || meta.file_type().is_symlink(),
        )),
        Err(e) if is_transport_error(&e) => Err(transport_message(&e, false)),
        Err(_) => Err(VERIFY_FAILED.into()),
    }
}

pub(super) fn identity_of(path: &Path) -> Result<ItemIdentity, String> {
    inspect_payload(path).map(|(id, _)| id)
}

fn verify_landed(
    landed: &Path,
    files_path: &Path,
    expected: &ItemIdentity,
) -> Result<(), RestoreError> {
    let now = landed
        .symlink_metadata()
        .map_err(|_| RestoreError::unknown(RESTORE_TIMED_OUT))?;
    if expected.same_content(&ItemIdentity::record(&now)) {
        return Ok(());
    }
    Err(put_back(landed, files_path))
}

// Returns an item that is not this step's to the Trash, and says where it ended up.
fn put_back(landed: &Path, files_path: &Path) -> RestoreError {
    match rename_noreplace(landed, files_path) {
        Ok(()) => ENTRY_CHANGED.into(),
        Err(e) if is_transport_error(&e) => map_move_err(e),
        Err(_) => ENTRY_STRANDED.into(),
    }
}

fn fallback_hooks_armed() -> bool {
    #[cfg(test)]
    {
        crate::backend::renamecompat::test_fallback_hooks_armed()
    }
    #[cfg(not(test))]
    {
        false
    }
}

// Only for the link, the rename and what follows them: a lost connection there leaves the outcome unknown.
fn map_move_err(e: std::io::Error) -> RestoreError {
    if e.kind() == ErrorKind::AlreadyExists {
        crate::backend::homerestore::RESTORE_TAKEN.into()
    } else if is_transport_error(&e) {
        RestoreError::unknown(transport_message(&e, false))
    } else {
        crate::error::from_io("undo", "", &e).msg.into()
    }
}

pub(super) fn restore_in(
    trash: TargetTrash<'_>,
    name: &OsStr,
    target: &Path,
    signals: &RestoreSignals<'_>,
    before_rename: impl FnOnce(),
) -> Result<(), RestoreError> {
    let (top, root, volume, files_fd, info_fd) = trash.handles();
    let rel = target
        .strip_prefix(top)
        .map_err(|_| VERIFY_FAILED.to_string())?;
    let (parents, leaf) =
        split_relative_components(rel).ok_or_else(|| VERIFY_FAILED.to_string())?;
    let files_path = locations::fd_path(files_fd).join(name);
    let info_dir = locations::fd_path(info_fd);
    let info_path = info_dir.join(info_name(name));
    let (dev_res, payload_res, record_res, parent_res) = std::thread::scope(|scope| {
        let dev_task = scope.spawn(|| match trash {
            TargetTrash::Ready(loc) => Ok(loc.dev),
            TargetTrash::Pending(p) | TargetTrash::Held(p, ..) => match p.verify(signals.answered) {
                Ok(Some(dev)) => Ok(dev),
                Ok(None) => Err(VERIFY_FAILED.into()),
                Err(e) if is_transport_error(&e) => Err(transport_message(&e, false)),
                Err(_) => Err(VERIFY_FAILED.into()),
            },
        });
        let payload_task = scope.spawn(|| {
            let res = inspect_payload(&files_path);
            if res.is_ok() {
                (signals.answered)();
            }
            res
        });
        let parent_task = scope.spawn(|| match &trash {
            // A mount below the held folder has fewer parents than that and is walked from its own top.
            TargetTrash::Held(_, dir, below) if *below <= parents.len() => {
                let held = dir.metadata().map_err(|e| e.to_string())?.dev();
                (signals.answered)();
                let above = parents.len() - below;
                let (dir, mut devs, reached) = walk_existing_parents(dir, &parents[above..], signals)?;
                devs.push(held);
                Ok((dir, devs, above + reached))
            }
            _ => walk_existing_parents(volume, &parents, signals),
        });
        let record_res = read_record(&info_path, root, signals.answered);
        (
            dev_task
                .join()
                .unwrap_or_else(|_| Err(VERIFY_FAILED.into())),
            payload_task
                .join()
                .unwrap_or_else(|_| Err(VERIFY_FAILED.into())),
            record_res,
            parent_task
                .join()
                .unwrap_or_else(|_| Err(VERIFY_FAILED.into())),
        )
    });
    let expected_dev = dev_res?;
    let (payload, linkable) = payload_res?;
    let (file, record, original) = record_res?;
    if !original.starts_with(top) || original == top {
        return Err(VERIFY_FAILED.into());
    }
    if original != target {
        return Err("the Trash entry's original location changed".into());
    }
    let (existing_dir, parent_devs, reached) = parent_res?;
    if parent_devs.into_iter().any(|dev| dev != expected_dev) {
        return Err(SYMLINK_REFUSED.into());
    }
    let parent_dir = if reached < parents.len() {
        create_missing_parents(existing_dir, expected_dev, &parents[reached..], signals)?
    } else {
        existing_dir
    };
    let dest_via_fd = locations::fd_path(&parent_dir).join(leaf);
    before_rename();
    for (path, expected) in [(&files_path, &payload), (&info_path, &record)] {
        let now = identity_of(path)?;
        (signals.answered)();
        if !expected.unedited(&now) {
            return Err(ENTRY_CHANGED.into());
        }
    }
    if signals.cancelled.load(Ordering::Acquire) {
        return Err(RESTORE_TIMED_OUT.into());
    }
    signals.rename_started.store(true, Ordering::Release);
    let direct_linked = std::thread::scope(|scope| -> Result<bool, RestoreError> {
        scope.spawn(move || {
            drop(file);
            (signals.answered)();
        });
        if linkable && !fallback_hooks_armed() {
            match std::fs::hard_link(&files_path, &dest_via_fd) {
                Ok(()) => {
                    (signals.answered)();
                    return Ok(true);
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists || is_transport_error(&e) => {
                    return Err(map_move_err(e))
                }
                Err(_) => {}
            }
        }
        rename_noreplace(&files_path, &dest_via_fd).map_err(map_move_err)?;
        (signals.answered)();
        Ok(false)
    })?;
    if !direct_linked {
        verify_landed(&dest_via_fd, &files_path, &payload)?;
        (signals.answered)();
        finish_claim(
            claim_record(&info_dir, &info_path, &record, signals.answered),
            &info_path,
            false,
        );
        return Ok(());
    }
    let (landed_meta, cleanup_res) = std::thread::scope(|scope| {
        let verify_task = scope.spawn(|| {
            let meta = dest_via_fd.symlink_metadata();
            if meta.is_ok() {
                (signals.answered)();
            }
            meta
        });
        let unlinked = std::fs::remove_file(&files_path);
        #[cfg(test)]
        let unlinked = unlinked.and_then(|()| locations::forced_error(target).map_or(Ok(()), Err));
        let cleanup_res = match unlinked {
            Ok(()) => {
                (signals.answered)();
                Ok(claim_record(
                    &info_dir,
                    &info_path,
                    &record,
                    signals.answered,
                ))
            }
            Err(e) => Err(map_move_err(e)),
        };
        (
            verify_task
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("join"))),
            cleanup_res,
        )
    });
    let Ok(now) = landed_meta else {
        if let Ok(claim) = cleanup_res {
            finish_claim(claim, &info_path, true);
        }
        return Err(RestoreError::unknown(RESTORE_TIMED_OUT));
    };
    if !payload.same_content(&ItemIdentity::record(&now)) {
        if let Ok(claim) = cleanup_res {
            finish_claim(claim, &info_path, true);
        }
        return Err(put_back(&dest_via_fd, &files_path));
    }
    let claim = cleanup_res?;
    finish_claim(claim, &info_path, false);
    Ok(())
}

#[cfg(test)]
#[path = "sshfs_restore_tests.rs"]
mod tests;
