// Silence-bounded, symlink-safe in-process restore for sshfs topdir Trash entries.
use super::sshfs::{
    is_in_flight, is_transport_error, run_bounded_cancellable, transport_message, STALL_DEADLINE,
};
use super::{destdir, info_name, locations, mount_body, mountinfo, records};
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::trash::Entry;
use crate::backend::undo::ItemIdentity;
use std::ffi::{OsStr, OsString};
use std::fs::{DirBuilder, File};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const RESTORE_TIMED_OUT: &str = "The Trash took too long to answer";
const RESTORE_UNKNOWN: &str =
    "The Trash took too long to answer; whether the item was restored is unknown";
const SYMLINK_REFUSED: &str =
    "a folder on the path is a symbolic link, so undo refused to restore there";
const VERIFY_FAILED: &str = "the Trash entry could not be verified";
const ENTRY_CHANGED: &str = "the Trash entry changed, so undo left it in the Trash";
const ENTRY_STRANDED: &str =
    "the Trash entry changed and could not go back to the Trash, so it is at the original location";
static CLAIM_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn restore_sshfs(entry: &Entry) -> Option<Result<(), String>> {
    let raw = entry.uri.strip_prefix(records::PREFIX)?;
    let path = PathBuf::from(OsString::from_vec(crate::paths::percent_decode_bytes(raw)));
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    let mounts = mountinfo::topdir_mounts_in(&mount_body());
    let (mount, _, kind) = mountinfo::deepest_topdir(&path, &mounts)?;
    if *kind != mountinfo::TopdirKind::Sshfs {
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
            "an item at that path is still moving to the Trash".into(),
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

fn lexical_inside_mount(mount: &Path, target: &Path) -> bool {
    if !target.is_absolute()
        || !target.starts_with(mount)
        || target == mount
        || target
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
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
        let locations = match locations::at_checked_reporting(&mount, false, answered) {
            Ok(locs) => locs,
            Err(error) if is_transport_error(&error) => {
                return Err(transport_message(&error, false));
            }
            Err(_) => return Err(VERIFY_FAILED.into()),
        };
        let location = locations
            .iter()
            .find(|loc| uri_path.parent() == Some(loc.root.join("files").as_path()))
            .ok_or_else(|| VERIFY_FAILED.to_string())?;
        restore_sshfs_in(
            location,
            &name,
            &target,
            answered,
            cancelled,
            &started_worker,
            || {},
        )
    });
    match outcome {
        Some(result) => result,
        None if rename_started.load(Ordering::Acquire) => Err(RESTORE_UNKNOWN.into()),
        None => Err(RESTORE_TIMED_OUT.into()),
    }
}

fn is_symlink_or_notdir(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR))
}

// Walks every parent component from the verified mount root with O_NOFOLLOW | O_DIRECTORY and checks st_dev so no server-controlled symlink can redirect undo outside the mount.
fn open_or_create_parent_nofollow(
    volume: &File,
    expected_dev: u64,
    parents: &[&OsStr],
    answered: &dyn Fn(),
    cancelled: &AtomicBool,
) -> Result<File, String> {
    let mut current = volume
        .try_clone()
        .map_err(|e| crate::error::from_io("undo", "", &e).msg)?;
    for comp in parents {
        if cancelled.load(Ordering::Acquire) {
            return Err(RESTORE_TIMED_OUT.into());
        }
        let next = locations::fd_path(&current).join(comp);
        let (dir, dev) = match locations::open_dir_nofollow(&next) {
            Ok(pair) => {
                answered();
                pair
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                answered();
                if cancelled.load(Ordering::Acquire) {
                    return Err(RESTORE_TIMED_OUT.into());
                }
                match DirBuilder::new().mode(0o755).create(&next) {
                    Ok(()) => answered(),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => answered(),
                    Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
                    Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
                }
                match locations::open_dir_nofollow(&next) {
                    Ok(pair) => {
                        answered();
                        pair
                    }
                    Err(e) if is_symlink_or_notdir(&e) => return Err(SYMLINK_REFUSED.into()),
                    Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
                    Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
                }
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

fn split_relative_components(rel: &Path) -> Option<(Vec<&OsStr>, &OsStr)> {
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

fn identity_of(path: &Path) -> Result<ItemIdentity, String> {
    match path.symlink_metadata() {
        Ok(meta) => Ok(ItemIdentity::record(&meta)),
        Err(e) if is_transport_error(&e) => Err(transport_message(&e, false)),
        Err(_) => Err(VERIFY_FAILED.into()),
    }
}

// sshfs answers a repeated lstat from its cache for up to 20 s, and a rename makes it ask the server again, so the item
// is checked where it landed and a replacement goes back under its own name.
fn verify_landed(landed: &Path, files_path: &Path, expected: &ItemIdentity) -> Result<(), String> {
    let now = landed
        .symlink_metadata()
        .map_err(|_| RESTORE_UNKNOWN.to_string())?;
    if expected.same_content(&ItemIdentity::record(&now)) {
        return Ok(());
    }
    Err(match rename_noreplace(landed, files_path) {
        Ok(()) => ENTRY_CHANGED.into(),
        Err(_) => ENTRY_STRANDED.into(),
    })
}

// The record is claimed under a name of its own for the same reason; one that is not this item's goes back unread.
fn discard_record(info: &Path, info_path: &Path, expected: &ItemIdentity, answered: &dyn Fn()) {
    let claim = info.join(format!(
        ".flea-undo-{}-{}-{}",
        crate::backend::manifestdir::current_uid(),
        std::process::id(),
        CLAIM_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    if claim.symlink_metadata().is_ok() || std::fs::rename(info_path, &claim).is_err() {
        return;
    }
    answered();
    let ours = identity_of(&claim).is_ok_and(|now| expected.same_content(&now));
    answered();
    if ours {
        let _ = std::fs::remove_file(&claim);
    } else {
        let _ = rename_noreplace(&claim, info_path);
    }
}

fn restore_sshfs_in(
    location: &locations::Location,
    name: &OsStr,
    target: &Path,
    answered: &dyn Fn(),
    cancelled: &AtomicBool,
    rename_started: &AtomicBool,
    before_rename: impl FnOnce(),
) -> Result<(), String> {
    let files_path = locations::fd_path(&location.files).join(name);
    let info_dir = locations::fd_path(&location.info);
    let info_path = info_dir.join(info_name(name));
    let payload = identity_of(&files_path)?;
    answered();
    let file = match crate::backend::regfile::open_if_regular(&info_path, crate::oflags::O_NOFOLLOW)
    {
        Ok(file) => {
            answered();
            file
        }
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    let meta = match file.metadata() {
        Ok(meta) => {
            answered();
            meta
        }
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    if meta.len() > records::MAX_RECORD_BYTES {
        return Err(VERIFY_FAILED.into());
    }
    let record = ItemIdentity::record(&meta);
    let original = match crate::backend::trashdelete::original_path(file.as_file(), &location.root)
    {
        Ok(orig) => {
            answered();
            orig
        }
        Err(_) => return Err(VERIFY_FAILED.into()),
    };
    if !original.starts_with(&location.top) || original == location.top {
        return Err(VERIFY_FAILED.into());
    }
    if original != target {
        return Err("the Trash entry's original location changed".into());
    }
    let rel = target
        .strip_prefix(&location.top)
        .map_err(|_| VERIFY_FAILED.to_string())?;
    let (parents, leaf) =
        split_relative_components(rel).ok_or_else(|| VERIFY_FAILED.to_string())?;
    let parent_dir =
        open_or_create_parent_nofollow(&location.volume, location.dev, &parents, answered, cancelled)?;
    let dest_via_fd = locations::fd_path(&parent_dir).join(leaf);
    match dest_via_fd.symlink_metadata() {
        Ok(_) => return Err(crate::backend::homerestore::RESTORE_TAKEN.into()),
        Err(e) if e.kind() == ErrorKind::NotFound => answered(),
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false)),
        Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
    }
    before_rename();
    for (path, expected) in [(&files_path, &payload), (&info_path, &record)] {
        let now = identity_of(path)?;
        answered();
        if !expected.unedited(&now) {
            return Err(ENTRY_CHANGED.into());
        }
    }
    if cancelled.load(Ordering::Acquire) {
        return Err(RESTORE_TIMED_OUT.into());
    }
    rename_started.store(true, Ordering::Release);
    // The payload leaves first: its record still reserves the name, so no other client can reuse it meanwhile.
    match rename_noreplace(&files_path, &dest_via_fd) {
        Ok(()) => answered(),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return Err(crate::backend::homerestore::RESTORE_TAKEN.into());
        }
        Err(e) if is_transport_error(&e) => return Err(transport_message(&e, true)),
        Err(e) => return Err(crate::error::from_io("undo", "", &e).msg),
    }
    verify_landed(&dest_via_fd, &files_path, &payload)?;
    answered();
    discard_record(&info_dir, &info_path, &record, answered);
    Ok(())
}

#[cfg(test)]
#[path = "sshfs_restore_tests.rs"]
mod tests;
