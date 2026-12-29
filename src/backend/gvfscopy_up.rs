// Staged native gio upload to GVFS network mounts (sftp and smb-share).
use super::super::gio::{self, Outcome, RemoveOutcome};
use super::super::mtp::{check_parent, parent_error};
use super::super::regular::{report_landed, torn_error};
use super::super::space;
use super::super::{cancel_err, cancelled, copy_err, landed, left_partial, Progress};
use super::{preflight, refused_entry, run_with_progress, Request, STAGE_TRIES};
use crate::backend::{collide::MTP_LEFTOVER, copystage, renamecompat};
use crate::error::FleaError;
use std::fs::{self, Metadata, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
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
    mode: u32,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum MoveLanding {
    Landed,
    TargetPartial,
    StageLeft,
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
        mode: req.mode,
    };
    if cancelled(p) {
        let err = cancel_err(req.dst.named);
        return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Cancel));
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
    if (req.src_meta.permissions().mode() & 0o7777) != req.mode {
        let _ = fs::set_permissions(stage.stage_at, Permissions::from_mode(req.mode));
    }
    match gio::run_move(
        stage.stage_named.as_os_str(),
        stage.dst_named.as_os_str(),
        p.cancel,
    ) {
        Ok(Outcome::Completed) => {}
        Ok(Outcome::Occupied) => {
            let e = io::Error::from_raw_os_error(libc::EEXIST);
            let err = refused_entry(&e, req.dst, p, req.src.at);
            return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
        }
        Ok(Outcome::Cancelled) => match move_landing(stage.stage_named, stage.stage_at, req.dst.at, len) {
            MoveLanding::Landed => {}
            MoveLanding::TargetPartial => {
                p.note_unverified_remnant();
                return Err(with_leftover(cancel_err(req.dst.named), stage.dst_named));
            }
            MoveLanding::StageLeft => {
                let err = cancel_err(req.dst.named);
                return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Cancel));
            }
        },
        Ok(Outcome::NoGio) => {
            if let Err(e) = renamecompat::rename_noreplace(stage.stage_at, req.dst.at) {
                let err = refused_entry(&e, req.dst, p, req.src.at);
                let owned = stage.stage_at.to_path_buf();
                let raw = match gio::call_bounded(stage.stage_named, move || fs::remove_file(&owned)) {
                    Some(Ok(())) => RemoveOutcome::Removed,
                    Some(Err(re)) if re.kind() == io::ErrorKind::NotFound => RemoveOutcome::NotFound,
                    Some(Err(_)) => RemoveOutcome::Failed,
                    None => RemoveOutcome::TimedOut,
                };
                let outcome = confirm_remove(stage_ref, raw);
                return Err(finish_discard(p, req.dst.named, stage_ref, err, outcome, FailureKind::Error));
            }
        }
        Err(msg) => match move_landing(stage.stage_named, stage.stage_at, req.dst.at, len) {
            MoveLanding::Landed => {}
            MoveLanding::TargetPartial => {
                let err = with_leftover(copy_err(req.dst.named, &msg), stage.dst_named);
                return Err(left_partial(p, req.dst.named, err));
            }
            MoveLanding::StageLeft => {
                let err = copy_err(req.dst.named, &msg);
                return Err(discard_stage(p, req.dst.named, stage_ref, err, FailureKind::Error));
            }
        },
    }
    let meta = landed::await_landed(req.dst.at, len, p.cancel)
        .map_err(|e| left_partial(p, req.dst.named, e.error("copy", req.dst.named)))?;
    crate::backend::copyfile::remember_landed(p, &meta);
    if let Some(writer) = p.manifest.as_mut() {
        writer.record_stat(req.dst.at, req.dst.named);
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
            mode: req.mode,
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
                let outcome = remove_stage(stage_ref, FailureKind::Error);
                // OpenSSH maps ENOSPC to SSH2_FX_FAILURE ("Unknown reason"); confirm space if the server filled mid-upload.
                let msg = if outcome.0 == RemoveOutcome::Removed
                    && msg.ends_with("Unknown reason")
                    && let Err(refusal) = space::precheck(req.dst, len, None)
                {
                    refusal
                } else {
                    msg
                };
                let err = copy_err(req.dst.named, &msg);
                return Err(finish_discard(p, req.dst.named, stage_ref, err, outcome, FailureKind::Error));
            }
        }
    }
    Err(copy_err(
        req.dst.named,
        "could not reserve a temporary file",
    ))
}

fn move_landing(stage_named: &Path, stage_at: &Path, dst_at: &Path, len: u64) -> MoveLanding {
    let (stage_owned, dst_owned) = (stage_at.to_path_buf(), dst_at.to_path_buf());
    gio::call_bounded(stage_named, move || {
        if !stage_owned.symlink_metadata().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            return MoveLanding::StageLeft;
        }
        match dst_owned.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() == len => MoveLanding::Landed,
            Ok(_) => MoveLanding::TargetPartial,
            Err(_) => MoveLanding::StageLeft,
        }
    })
    .unwrap_or(MoveLanding::StageLeft)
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

// Never run gio remove on stage.named once the parent folder was replaced or stopped answering.
fn remove_stage(stage: StageRef<'_>, kind: FailureKind) -> (RemoveOutcome, ParentState) {
    if kind == FailureKind::MovedParent {
        return (RemoveOutcome::Failed, ParentState::Replaced);
    }
    match check_parent_state(stage.named_parent, stage.parent_id) {
        ParentState::Replaced => return (RemoveOutcome::Failed, ParentState::Replaced),
        ParentState::Gone => return (RemoveOutcome::Failed, ParentState::Gone),
        ParentState::Same => {}
    }
    confirm_remove(stage, gio::remove_remote(stage.named.as_os_str()))
}

// Only accept "No such file" as removed when the destination folder still answers with its starting identity.
fn confirm_remove(stage: StageRef<'_>, raw: RemoveOutcome) -> (RemoveOutcome, ParentState) {
    match raw {
        RemoveOutcome::Removed => (RemoveOutcome::Removed, ParentState::Same),
        RemoveOutcome::NotFound => match check_parent_state(stage.named_parent, stage.parent_id) {
            ParentState::Same => (RemoveOutcome::Removed, ParentState::Same),
            state => (RemoveOutcome::NotFound, state),
        },
        RemoveOutcome::Failed => (raw, check_parent_state(stage.named_parent, stage.parent_id)),
        // Removal already hit the silence bound; skip further share calls and treat as unverified.
        RemoveOutcome::TimedOut => (RemoveOutcome::TimedOut, ParentState::Gone),
    }
}

fn discard_stage(
    p: &mut Progress<'_>,
    dst_named: &Path,
    stage: StageRef<'_>,
    err: FleaError,
    kind: FailureKind,
) -> FleaError {
    finish_discard(p, dst_named, stage, err, remove_stage(stage, kind), kind)
}

fn finish_discard(
    p: &mut Progress<'_>,
    dst_named: &Path,
    stage: StageRef<'_>,
    err: FleaError,
    (removed, parent_state): (RemoveOutcome, ParentState),
    kind: FailureKind,
) -> FleaError {
    if removed == RemoveOutcome::Removed {
        return err;
    }
    if parent_state == ParentState::Same && removed == RemoveOutcome::Failed {
        narrow_leftover_stage(stage.named, stage.at, stage.mode);
    }
    let err = with_leftover(err, stage.named);
    if kind == FailureKind::Error && parent_state != ParentState::Replaced {
        return left_partial(p, &dst_named.with_file_name(stage.leaf), err);
    }
    p.note_unverified_remnant();
    err
}

// Best-effort mode narrowing when a remote stage could not be removed so private bytes do not stay 0644.
fn narrow_leftover_stage(stage_named: &Path, stage_at: &Path, mode: u32) {
    let (narrow, owned) = (mode & 0o600, stage_at.to_path_buf());
    let _ = gio::call_bounded(stage_named, move || {
        if let Ok(meta) = owned.symlink_metadata()
            && meta.is_file()
            && (meta.permissions().mode() & 0o7777) != narrow
        {
            let _ = fs::set_permissions(&owned, Permissions::from_mode(narrow));
        }
    });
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
