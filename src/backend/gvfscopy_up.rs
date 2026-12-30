// Staged native gio upload to GVFS network mounts (sftp and smb-share).
use super::super::gio::{self, Outcome};
use super::super::mtp::{check_parent, parent_error};
use super::super::proof::Proof;
use super::super::regular::{report_landed, retain_unverified, torn_error};
use super::super::{cancel_err, cancelled, copy_err, landed, left_partial, Progress};
use super::{preflight, refused_entry, run_with_progress, Request, STAGE_TRIES};
use crate::backend::{collide::MTP_LEFTOVER, copystage, renamecompat, undo::ItemIdentity, unheld};
use crate::error::FleaError;
use std::fs::{self, Metadata};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

struct UploadStage<'a> {
    dst_named: &'a Path,
    dst_parent: &'a Path,
    named_parent: &'a Path,
    parent_meta: &'a Metadata,
    parent_id: (u64, u64),
    is_held: bool,
    stage_leaf: &'a str,
    stage_named: &'a Path,
    stage_at: &'a Path,
}

#[derive(Clone, Copy)]
struct StageRef<'a> {
    leaf: &'a str,
    named: &'a Path,
    at: &'a Path,
    named_parent: &'a Path,
    parent_id: (u64, u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    Cancel,
    Error,
    MovedParent,
}

#[cfg(test)]
static TEST_PARENT_STAT_DELAY_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(super) fn test_set_parent_stat_delay(delay: Option<std::time::Duration>) {
    TEST_PARENT_STAT_DELAY_MS.store(
        delay.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        std::sync::atomic::Ordering::Relaxed,
    );
}

#[cfg(test)]
pub(super) fn test_parent_is_gone(named_parent: &Path, expected: (u64, u64)) -> bool {
    check_parent_state(named_parent, expected) == ParentState::Gone
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParentState {
    Same,
    Replaced,
    Gone,
}

pub(super) fn upload(
    req: Request<'_>,
    dst_parent: &Path,
    dst_named: &Path,
    dst_parent_meta: io::Result<Metadata>,
    p: &mut Progress<'_>,
) -> Option<Result<(), FleaError>> {
    if let Err(e) = preflight(&req, p) {
        return Some(Err(e));
    }
    let named_parent = dst_named.parent()?;
    let parent_meta = match dst_parent_meta {
        Ok(m) => m,
        Err(e) => return Some(Err(parent_error(req.dst.named, &e))),
    };
    let parent_id = (parent_meta.dev(), parent_meta.ino());
    // DestDir hands copy_any /proc/self/fd/N/name for both at and named, so compare against spelled dst_named.
    let is_held = req.dst.at != dst_named;
    if is_held && let Err(e) = check_parent(req.dst.named, &parent_meta, fs::metadata(named_parent)) {
        return Some(Err(e));
    }
    let proc_src = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        req.source.as_file().as_raw_fd()
    ));
    let (stage_leaf, stage_named) =
        match copy_to_remote_stage(&req, &proc_src, named_parent, parent_id, p) {
            Ok(Some(staged)) => staged,
            Ok(None) => return None,
            Err(e) => return Some(Err(e)),
        };
    let stage_at = req.dst.at.with_file_name(&stage_leaf);
    let stage = UploadStage {
        dst_named,
        dst_parent,
        named_parent,
        parent_meta: &parent_meta,
        parent_id,
        is_held,
        stage_leaf: &stage_leaf,
        stage_named: &stage_named,
        stage_at: &stage_at,
    };
    Some(finish_upload(&req, &stage, p))
}

fn finish_upload(
    req: &Request<'_>,
    stage: &UploadStage<'_>,
    p: &mut Progress<'_>,
) -> Result<(), FleaError> {
    let stage_ref = StageRef {
        leaf: stage.stage_leaf,
        named: stage.stage_named,
        at: stage.stage_at,
        named_parent: stage.named_parent,
        parent_id: stage.parent_id,
    };
    if cancelled(p) {
        let err = cancel_err(req.dst.named);
        return Err(retain_stage(p, req.dst.named, stage_ref, err, FailureKind::Cancel));
    }
    let parent_check = if stage.is_held {
        check_parent(req.dst.named, stage.parent_meta, fs::metadata(stage.dst_parent))
    } else {
        Ok(())
    }
    .and_then(|()| check_parent(req.dst.named, stage.parent_meta, fs::metadata(stage.named_parent)));
    if let Err(e) = parent_check {
        return Err(discard_stage(p, req.dst.named, stage_ref, e, FailureKind::MovedParent));
    }
    if source_changed(req.src_meta, req.source.as_file(), req.src.at) {
        let err = torn_error(p, req.dst);
        return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
    }
    let len = req.src_meta.len();
    let (proof, checked) = match Proof::compare(req.source.as_file(), stage.stage_at, len, p.cancel) {
        Ok((proof, checked)) => (proof, ItemIdentity::record(&checked)),
        Err(_) => {
            let (error, kind) = if cancelled(p) {
                (cancel_err(req.dst.named), FailureKind::Cancel)
            } else {
                (torn_error(p, req.dst), FailureKind::Error)
            };
            return Err(retain_stage(p, req.dst.named, stage_ref, error, kind));
        }
    };
    if source_changed(req.src_meta, req.source.as_file(), req.src.at)
        || !stage.stage_at.symlink_metadata().is_ok_and(|meta| checked.unchanged_for_move(&ItemIdentity::record(&meta)))
    {
        return Err(retain_stage(p, req.dst.named, stage_ref, torn_error(p, req.dst), FailureKind::Error));
    }
    let move_result = gio::run_move(stage.stage_named.as_os_str(), stage.dst_named.as_os_str(), p.cancel);
    let error = match move_result {
        Ok(Outcome::Completed) => None,
        Ok(Outcome::Occupied) => {
            let e = io::Error::from_raw_os_error(libc::EEXIST);
            let err = refused_entry(&e, req.dst, p, req.src.at);
            return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
        }
        Ok(Outcome::Cancelled) => Some((cancel_err(req.dst.named), FailureKind::Cancel)),
        Ok(Outcome::NoGio) => {
            if let Err(e) = renamecompat::rename_noreplace(stage.stage_at, req.dst.at) {
                let err = refused_entry(&e, req.dst, p, req.src.at);
                return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
            }
            None
        }
        Err(msg) => Some((copy_err(req.dst.named, &msg), FailureKind::Error)),
    };
    enum Location {
        Stage,
        Final(Metadata),
        Missing,
    }
    let meta = if let Some((error, kind)) = error {
        let (stage_at, dst_at) = (stage.stage_at.to_owned(), req.dst.at.to_owned());
        let checked_parts = checked.parts();
        let where_landed = gio::call_bounded(stage.stage_named, move || {
            match stage_at.symlink_metadata() {
                Ok(meta) if (meta.dev(), meta.ino()) == (checked_parts.0, checked_parts.1) => return Ok(Location::Stage),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            match dst_at.symlink_metadata() {
                Ok(meta) => Ok(Location::Final(meta)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Location::Missing),
                Err(e) => Err(e),
            }
        });
        match where_landed {
            None | Some(Err(_)) if cancelled(p) => {
                let error = cancel_err(req.dst.named);
                let mut error = retain_unverified(p, Some(stage.stage_named.to_path_buf()), error);
                error.msg.push_str(&format!(" Possible final name: {:?}.", flea::bytename::path_text(stage.dst_named)));
                return Err(error);
            }
            Some(Ok(Location::Final(_))) if cancelled(p) => {
                return Err(retain_unverified(p, Some(stage.dst_named.to_path_buf()), cancel_err(req.dst.named)));
            }
            Some(Ok(Location::Stage)) if cancelled(p) => {
                return Err(retain_stage(p, req.dst.named, stage_ref, cancel_err(req.dst.named), FailureKind::Cancel));
            }
            Some(Ok(Location::Final(meta))) if checked.unedited(&ItemIdentity::record(&meta)) => meta,
            _ => return Err(discard_stage(p, req.dst.named, stage_ref, error, kind)),
        }
    } else {
        if cancelled(p) {
            return Err(retain_unverified(p, Some(stage.dst_named.to_path_buf()), cancel_err(req.dst.named)));
        }
        let meta = landed::await_landed(req.dst.at, len, p.cancel)
            .map_err(|e| landed::unverified(p, req.dst, e))?;
        if !checked.unedited(&ItemIdentity::record(&meta)) {
            return Err(landed::unverified(p, req.dst, landed::Unlanded::Replaced));
        }
        meta
    };
    let verified = proof.verify(None, req.dst.at, p.cancel).is_ok_and(|after| {
        ItemIdentity::record(&meta).unchanged_for_move(&ItemIdentity::record(&after))
    });
    if !verified {
        let error = if cancelled(p) { cancel_err(req.dst.named) } else { torn_error(p, req.dst) };
        return Err(retain_unverified(p, Some(stage.dst_named.to_path_buf()), error));
    }
    // A helper-created inode has no exclusive writer. Even matching bytes confer no Undo ownership.
    p.note_unverified_remnant();
    if p.tree.is_none() && let Some(durability) = p.durability.as_mut() {
        durability.landed = Some(ItemIdentity::record(&meta).unproven());
    }
    report_landed(p, req.dst, len, req.total);
    if let Some(carried) = p.tree.as_mut() {
        *carried += len;
    }
    Ok(())
}

fn copy_to_remote_stage(
    req: &Request<'_>,
    proc_src: &Path,
    named_parent: &Path,
    parent_id: (u64, u64),
    p: &mut Progress<'_>,
) -> Result<Option<(String, PathBuf)>, FleaError> {
    let len = req.src_meta.len();
    for _ in 0..STAGE_TRIES {
        let leaf = copystage::next_leaf();
        let stage_named = named_parent.join(&leaf);
        let stage_at = req.dst.at.with_file_name(&leaf);
        let stage_ref = StageRef {
            leaf: &leaf,
            named: &stage_named,
            at: &stage_at,
            named_parent,
            parent_id,
        };
        match run_with_progress(proc_src, &stage_named, len, req.total, p) {
            Ok(Outcome::Completed) => return Ok(Some((leaf, stage_named))),
            Ok(Outcome::NoGio) => return Ok(None),
            Ok(Outcome::Occupied) => continue,
            Ok(Outcome::Cancelled) => {
                let err = cancel_err(req.dst.named);
                return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Cancel));
            }
            Err(msg) => {
                let err = copy_err(req.dst.named, &msg);
                return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
            }
        }
    }
    Err(copy_err(
        req.dst.named,
        "could not reserve a temporary file",
    ))
}

fn check_parent_state(named_parent: &Path, expected: (u64, u64)) -> ParentState {
    let owned = named_parent.to_path_buf();
    let meta = gio::call_bounded(named_parent, move || {
        #[cfg(test)]
        {
            let ms = TEST_PARENT_STAT_DELAY_MS.load(std::sync::atomic::Ordering::Relaxed);
            if ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        }
        fs::metadata(&owned)
    });
    match meta {
        Some(Ok(m)) if (m.dev(), m.ino()) == expected => ParentState::Same,
        Some(Ok(_)) => ParentState::Replaced,
        Some(Err(_)) | None => ParentState::Gone,
    }
}

// A helper-created stage may belong to another writer, including after a failed or cancelled upload.
fn discard_stage(p: &mut Progress, dst: &Path, stage: StageRef<'_>, error: FleaError, kind: FailureKind) -> FleaError {
    let parent = if kind == FailureKind::MovedParent {
        ParentState::Replaced
    } else {
        check_parent_state(stage.named_parent, stage.parent_id)
    };
    if parent == ParentState::Same {
        let at = stage.at.to_owned();
        let absent = gio::call_bounded(stage.named, move || {
            at.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        });
        if absent == Some(true) && check_parent_state(stage.named_parent, stage.parent_id) == ParentState::Same {
            return error;
        }
    }
    let kind = if parent == ParentState::Replaced { FailureKind::MovedParent } else { kind };
    retain_stage(p, dst, stage, error, kind)
}

fn retain_stage(p: &mut Progress, dst: &Path, stage: StageRef<'_>, mut error: FleaError, kind: FailureKind) -> FleaError {
    p.note_unverified_remnant();
    error.where_ = unheld::RETAINED.into();
    let error = with_leftover(error, stage.named);
    if kind == FailureKind::Error {
        return left_partial(p, &dst.with_file_name(stage.leaf), error);
    }
    error
}

fn with_leftover(mut error: FleaError, leftover: &Path) -> FleaError {
    error.msg = format!("{}{MTP_LEFTOVER}{:?}.", error.msg, leftover.to_string_lossy());
    error
}

pub(super) fn source_shape(m: &Metadata) -> (u64, u64, u64, i64, i64) {
    (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec())
}

pub(super) fn source_changed(before: &Metadata, file: &fs::File, path: &Path) -> bool {
    let now = file.metadata().or_else(|_| path.symlink_metadata());
    now.is_ok_and(|now| source_shape(&now) != source_shape(before))
}
