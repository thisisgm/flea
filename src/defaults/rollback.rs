// Snapshot and concurrent-edit-safe rollback for ~/.config/mimeapps.list.
use super::drop::{
    all_handlers, drop_default, has_meaningful_content, matches_prior_outside_claimed,
    undo_claimed_key, user_handlers,
};
use super::{DESKTOP_ID, MIMEAPPS_MAX, Refusal};
use crate::error::io_message;
use crate::userfile::{read_text, replace_file, replace_file_with_mode, restore_file_mode};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

// Bounded headroom above MIMEAPPS_MAX so rollback can still verify a file pushed just past 1 MiB by our own xdg-mime writes.
const ROLLBACK_HEADROOM: u64 = 4096;

pub(super) enum PriorMimeapps {
    Absent,
    Present {
        content: String,
        mode: u32,
        was_symlink: bool,
    },
}

fn read_err(path: &Path, e: &std::io::Error) -> String {
    format!("{} could not be read: {}", path.display(), io_message(e))
}

pub(super) fn snapshot_mimeapps(path: &Path) -> Result<PriorMimeapps, Refusal> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PriorMimeapps::Absent),
        Err(e) => Err(read_err(path, &e).into()),
        Ok(lmeta) => {
            let was_symlink = lmeta.file_type().is_symlink();
            let target_meta = if was_symlink {
                match fs::metadata(path) {
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        return Err(format!(
                            "{} is a dangling symlink; fix or remove it before changing defaults",
                            path.display()
                        )
                        .into());
                    }
                    Err(e) => return Err(read_err(path, &e).into()),
                    Ok(meta) => meta,
                }
            } else {
                lmeta
            };
            let mode = target_meta.permissions().mode() & 0o7777;
            let content = read_text(path, MIMEAPPS_MAX).map_err(|e| read_err(path, &e))?;
            Ok(PriorMimeapps::Present {
                content,
                mode,
                was_symlink,
            })
        }
    }
}

pub(super) fn rollback_mimeapps(
    path: &Path,
    prior: &PriorMimeapps,
    claimed_now: &[&str],
) -> Result<(), String> {
    if claimed_now.is_empty() {
        return Ok(());
    }
    match prior {
        PriorMimeapps::Absent => rollback_absent(path, claimed_now),
        PriorMimeapps::Present {
            content,
            mode,
            was_symlink,
        } => rollback_present(path, content, *mode, *was_symlink, claimed_now),
    }
}

fn rollback_absent(path: &Path, claimed_now: &[&str]) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_message(&e)),
        Ok(meta) if !meta.file_type().is_file() => {
            return Err("path is no longer a regular file; left untouched".to_string());
        }
        Ok(_) => {}
    }
    let current = read_text(path, MIMEAPPS_MAX + ROLLBACK_HEADROOM).map_err(|e| {
        format!(
            "could not verify current contents ({}); left untouched",
            io_message(&e)
        )
    })?;
    let mut updated = current;
    let mut removed_any = false;
    for mime in claimed_now {
        if let Some(next) = drop_default(&updated, mime, DESKTOP_ID) {
            updated = next;
            removed_any = true;
        }
    }
    if !removed_any {
        return Err(
            "file was created or modified concurrently and does not carry Flea's entries; left untouched"
                .to_string(),
        );
    }
    if !has_meaningful_content(&updated) {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_message(&e)),
        };
    }
    if updated.len() as u64 > MIMEAPPS_MAX {
        return Err("surgical rollback would exceed 1 MiB; left untouched".to_string());
    }
    replace_file(path, &updated)
}

fn rollback_present(
    path: &Path,
    prior_text: &str,
    prior_mode: u32,
    was_symlink: bool,
    claimed_now: &[&str],
) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err("file was removed concurrently; left untouched".to_string());
        }
        Err(e) => return Err(io_message(&e)),
        Ok(lmeta) => {
            if lmeta.file_type().is_symlink() != was_symlink {
                return Err("path file type changed concurrently; left untouched".to_string());
            }
            if was_symlink {
                if !fs::metadata(path).is_ok_and(|m| m.is_file()) {
                    return Err(
                        "symlink target is no longer a regular file; left untouched".to_string(),
                    );
                }
            } else if !lmeta.file_type().is_file() {
                return Err("path is no longer a regular file; left untouched".to_string());
            }
        }
    }
    let current = read_text(path, MIMEAPPS_MAX + ROLLBACK_HEADROOM).map_err(|e| {
        format!(
            "could not verify current contents ({}); left untouched",
            io_message(&e)
        )
    })?;
    if current == prior_text {
        return restore_file_mode(path, prior_mode);
    }
    if matches_prior_outside_claimed(prior_text, &current, claimed_now, DESKTOP_ID) {
        return replace_file_with_mode(path, prior_text, prior_mode);
    }
    let mut updated = current;
    let mut changed = false;
    let mut unverified = Vec::new();
    for &mime in claimed_now {
        let prior_handlers = user_handlers(prior_text, mime, DESKTOP_ID);
        if let Some(next) = undo_claimed_key(&updated, mime, DESKTOP_ID, &prior_handlers) {
            updated = next;
            changed = true;
        } else if all_handlers(&updated, mime) != all_handlers(prior_text, mime) {
            unverified.push(mime);
        }
    }
    if changed {
        if updated.len() as u64 > MIMEAPPS_MAX {
            return Err("surgical rollback would exceed 1 MiB; left untouched".to_string());
        }
        replace_file_with_mode(path, &updated, prior_mode)?;
    }
    if !unverified.is_empty() {
        return Err(format!(
            "concurrent edits to {} left untouched",
            unverified.join(", ")
        ));
    }
    Ok(())
}
