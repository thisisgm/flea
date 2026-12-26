// Silence-bounded, symlink-safe in-process restore for sshfs and kernel NFS topdir Trash entries.
use super::restore_parent::{
    create_missing_parents, split_relative_components, walk_existing_parents,
};
use super::restore_record::{claim_record, finish_claim, read_record};
use super::sshfs::{
    is_in_flight, is_transport_error, run_bounded_cancellable, transport_message, STALL_DEADLINE,
};
use super::{destdir, info_name, locations, mount_body, mountinfo, records};
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::trash::Entry;
use crate::backend::undo::ItemIdentity;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
    fn alone(self) -> String {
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
}

impl<'a> TargetTrash<'a> {
    fn handles(&self) -> (&Path, &Path, &File, &File, &File) {
        match self {
            Self::Ready(l) => (&l.top, &l.root, &l.volume, &l.files, &l.info),
            Self::Pending(p) => (&p.top, &p.root, &p.volume, &p.files, &p.info),
        }
    }
}

pub(super) fn restore_sshfs(entry: &Entry) -> Option<Result<(), String>> {
    let raw = entry.uri.strip_prefix(records::PREFIX)?;
    let path = PathBuf::from(OsString::from_vec(crate::paths::percent_decode_bytes(raw)));
    if path
        .components()
        .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    let mounts = mountinfo::topdir_mounts_in(&mount_body());
    let (mount, _, kind) = mountinfo::deepest_topdir(&path, &mounts)?;
    if *kind != mountinfo::TopdirKind::Remote {
        return None;
    }
    let Some(name) = path.file_name().map(OsStr::to_os_string) else {
        return Some(Err(VERIFY_FAILED.into()));
    };
    let target = destdir::spelled(&entry.original).into_owned();
    if !lexical_inside_mount(mount, &target) {
        return Some(Err(VERIFY_FAILED.into()));
    }
    if is_in_flight(&target) {
        return Some(Err(
            "an item at that path is still moving to the Trash".into()
        ));
    }
    Some(restore_sshfs_bounded(
        mount.clone(),
        path,
        name,
        target,
        STALL_DEADLINE,
    ))
}

pub(super) fn lexical_inside_mount(mount: &Path, target: &Path) -> bool {
    if !target.is_absolute()
        || !target.starts_with(mount)
        || target == mount
        || target
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let uid = crate::backend::manifestdir::current_uid();
    !target.starts_with(mount.join(".Trash"))
        && !target.starts_with(mount.join(format!(".Trash-{uid}")))
}

fn restore_sshfs_bounded(
    mount: PathBuf,
    uri_path: PathBuf,
    name: OsString,
    target: PathBuf,
    silence: Duration,
) -> Result<(), String> {
    let rename_started = Arc::new(AtomicBool::new(false));
    let started_worker = Arc::clone(&rename_started);
    let outcome = run_bounded_cancellable(silence, move |answered, cancelled| {
        let pending = match locations::open_uri_handles(&mount, &uri_path, answered) {
            Ok(Some(loc)) => loc,
            Ok(None) => return Err(VERIFY_FAILED.into()),
            Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false).into()),
            Err(_) => return Err(VERIFY_FAILED.into()),
        };
        let signals = RestoreSignals {
            answered,
            cancelled,
            rename_started: &started_worker,
        };
        restore_in(
            TargetTrash::Pending(&pending),
            &name,
            &target,
            &signals,
            || {},
        )
    });
    match outcome {
        Some(result) => result.map_err(RestoreError::alone),
        None if rename_started.load(Ordering::Acquire) => {
            Err(RestoreError::unknown(RESTORE_TIMED_OUT).alone())
        }
        None => Err(RESTORE_TIMED_OUT.into()),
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
            TargetTrash::Pending(p) => match p.verify(signals.answered) {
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
        let parent_task = scope.spawn(|| walk_existing_parents(volume, &parents, signals));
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
