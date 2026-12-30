// Native gio copy path for GVFS network mounts (sftp and smb-share), staged both ways.
use super::gio;
use super::mtp::{check_parent, gvfs_copy_route, gvfs_route, GvfsRoute};
use super::regular::{commit_staged, discard_copy, torn_error, Commit};
use super::stream::FIRST_CONFIRM_BYTES;
use super::{cancel_err, cancelled, copy_err, keep_mtime, left_partial, At, Progress};
use crate::backend::{
    copyread::FUSE_MAGIC,
    copystage::{self, Stage},
    opsreq::destdir,
    regfile::RegularFile,
    undo::leafclaim::Refused,
    unheld::{self, Kind},
};
use crate::error::{from_io, FleaError};
use std::fs::{self, File, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[path = "gvfscopy_up.rs"]
mod up;

#[path = "gvfsoutput.rs"]
mod output;

// Starting gio for each small SFTP download costs more than streaming through FUSE.
pub(super) const MIN_BYTES: u64 = 64 * 1024;
const SFTP_DOWNLOAD_MIN_BYTES: u64 = 768 * 1024;
const STAGE_TRIES: u32 = 8;

#[cfg(test)]
thread_local! {
    static TEST_MIN_BYTES: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn test_set_min_bytes(limit: Option<u64>) {
    TEST_MIN_BYTES.with(|slot| slot.set(limit));
}

#[cfg(test)]
pub(super) fn test_take_spawns() -> usize {
    gio::test_take_spawns()
}

fn min_bytes(default: u64) -> u64 {
    #[cfg(test)]
    if let Some(limit) = TEST_MIN_BYTES.with(|slot| slot.get()) {
        return limit;
    }
    default
}

pub(super) fn route_for(src: &Path, dst: &Path, len: u64) -> Option<GvfsRoute> {
    if len < min_bytes(MIN_BYTES) {
        return None;
    }
    gvfs_copy_route(src, dst, len >= min_bytes(SFTP_DOWNLOAD_MIN_BYTES))
}

// A small SFTP download streams, and still gets its mode as from gio, whatever a default ACL of the folder withholds.
// gio never writes into a FUSE folder, so there the folder or its server keeps deciding the mode.
pub(super) fn streams_with_mode(src: &Path, dst: &Path, len: u64, dest_magic: Option<i64>) -> bool {
    len >= min_bytes(MIN_BYTES)
        && copystage::stages(dest_magic)
        && gvfs_route(src, dst) == Some(GvfsRoute::Download)
}

pub(super) struct Request<'a> {
    pub route: GvfsRoute,
    pub src: At<'a>,
    pub source: &'a RegularFile,
    pub src_meta: &'a Metadata,
    pub dst: At<'a>,
    pub total: u64,
    pub dest_magic: Option<i64>,
    pub source_magic: Option<i64>,
    pub mode: u32,
    pub durable: bool,
}

pub(super) fn try_copy(req: Request<'_>, p: &mut Progress<'_>) -> Option<Result<(), FleaError>> {
    let dst_parent = req.dst.at.parent()?;
    match req.route {
        GvfsRoute::Download => {
            if !copystage::stages(req.dest_magic) {
                return None;
            }
            // If dst_parent is a local alias onto the same FUSE mount, keep the streaming path.
            if req.dest_magic == Some(FUSE_MAGIC)
                && fs::metadata(dst_parent).is_ok_and(|dir| dir.dev() == req.src_meta.dev())
            {
                return None;
            }
            download(req, dst_parent, p)
        }
        GvfsRoute::Upload => {
            let dst_named = destdir::spelled(req.dst.named);
            let dst_parent_meta = fs::metadata(dst_parent);
            if req.source_magic == Some(FUSE_MAGIC)
                && dst_parent_meta
                    .as_ref()
                    .is_ok_and(|dir| dir.dev() == req.src_meta.dev())
            {
                return None;
            }
            up::upload(req, dst_parent, &dst_named, dst_parent_meta, p)
        }
    }
}

fn download(
    req: Request<'_>,
    dst_parent: &Path,
    p: &mut Progress<'_>,
) -> Option<Result<(), FleaError>> {
    if let Err(e) = preflight(&req, p) {
        return Some(Err(e));
    }
    let src_named = destdir::spelled(req.src.named);
    let src_parent_held = match verify_src_tree(&req, &src_named, p) {
        Ok(held) => held,
        Err(e) => return Some(Err(e)),
    };
    let downloaded = match copy_to_local_stage(&req, &src_named, dst_parent, p) {
        Ok(Some(stage)) => stage,
        Ok(None) => return None,
        Err(e) => return Some(Err(e)),
    };
    Some(finish_download(
        &req,
        &src_named,
        src_parent_held.as_ref(),
        downloaded,
        p,
    ))
}

fn finish_download(
    req: &Request<'_>,
    src_named: &Path,
    src_parent_held: Option<&Metadata>,
    (stage, w, stage_meta): (Stage, File, Metadata),
    p: &mut Progress<'_>,
) -> Result<(), FleaError> {
    let discard = |p: &mut Progress<'_>, error| discard_copy(p, req.dst, &stage, Some(&stage_meta), error);
    if cancelled(p) {
        return Err(discard(p, cancel_err(req.dst.named)));
    }
    if let Some(held) = src_parent_held
        && let Some(named_parent) = src_named.parent()
        && let Err(e) = check_parent(req.src.named, held, fs::metadata(named_parent))
    {
        return Err(discard(p, e));
    }
    if up::source_changed(req.src_meta, req.source.as_file(), req.src.at)
        || named_source_changed(req.src_meta, src_named)
    {
        return Err(discard(p, torn_error(p, req.dst)));
    }
    let len = req.src_meta.len();
    if stage_meta.len() != len {
        return Err(discard(p, copy_err(req.dst.named, super::landed::FILE_UNCONFIRMED)));
    }
    if !stage.still_written(Some(&stage_meta)) {
        return Err(discard(p, torn_error(p, req.dst)));
    }
    let _ = w.set_permissions(Permissions::from_mode(req.mode));
    keep_mtime(&w, req.src_meta);
    // GVFS FUSE exposes no user xattrs, so skipping lgetxattr avoids a full path revalidation.
    commit_staged(
        Commit {
            src: req.src,
            dst: req.dst,
            stage: &stage,
            done: len,
            len,
            total: req.total,
            durable: req.durable,
            inflight: len >= FIRST_CONFIRM_BYTES,
            send_final_bytes: true,
        },
        w,
        p,
    )
}

// Issue 109: gvfsd-sftp creates local targets with G_FILE_CREATE_NONE (0644 under umask 022)
// and only sets the source mode on close, so stage inside a 0700 .flea-part- directory.
fn copy_to_local_stage(
    req: &Request<'_>,
    src_named: &Path,
    dst_parent: &Path,
    p: &mut Progress<'_>,
) -> Result<Option<(Stage, File, Metadata)>, FleaError> {
    let len = req.src_meta.len();
    for _ in 0..STAGE_TRIES {
        let dir_at = dst_parent.join(copystage::download_leaf());
        match fs::DirBuilder::new().mode(0o700).create(&dir_at) {
            Ok(()) => {}
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => continue,
            Err(e) => return Err(refused_entry(&e, req.dst, p, req.src.at)),
        }
        let held = super::open_dir(&dir_at)
            .map_err(|e| from_io("copy", &req.dst.named.to_string_lossy(), &e))?;
        let held_at = super::held_path(&held);
        let file_at = held_at.join(output::LEAF);
        let stage_watch = output::Watch::new(&held, &held_at);
        let outcome = match &stage_watch {
            Ok(_) => run_with_progress(src_named, &child_path(&file_at), len, req.total, p),
            Err(_) => Ok(gio::Outcome::NoGio),
        };
        if matches!(outcome, Ok(gio::Outcome::Completed)) {
            if let Ok((file, meta)) = stage_watch.and_then(|watch| watch.bind(&file_at)) {
                return Ok(Some((Stage::existing_in_dir(dir_at, file_at, held, req.dest_magic), file, meta)));
            }
            // Exit status cannot authorize any operation on an occupant whose creation was not verified.
            let error = if cancelled(p) { cancel_err(req.dst.named) } else { torn_error(p, req.dst) };
            return Err(download_leftover(p, &held, error));
        }
        if matches!(outcome, Ok(gio::Outcome::Occupied)) {
            return Err(download_leftover(p, &held, torn_error(p, req.dst)));
        }
        let cleanup = copystage::clear_empty(&dir_at, &held);
        let mut error = match outcome {
            Ok(gio::Outcome::NoGio) if cleanup.is_ok() => return Ok(None),
            Ok(gio::Outcome::NoGio) => torn_error(p, req.dst),
            Ok(gio::Outcome::Cancelled) => cancel_err(req.dst.named),
            Err(msg) => copy_err(req.dst.named, &msg),
            Ok(gio::Outcome::Completed | gio::Outcome::Occupied) => unreachable!("handled download outcome"),
        };
        if let Err(cleanup) = cleanup {
            super::cleanup_error(&mut error, &cleanup);
            if matches!(cleanup, Refused::Kept(..)) {
                return Err(super::kept_cleanup(p, cleanup, error));
            }
            return Err(download_leftover(p, &held, error));
        }
        return Err(error);
    }
    Err(copy_err(
        req.dst.named,
        "could not reserve a temporary file",
    ))
}

fn run_with_progress(
    src: &Path,
    dst: &Path,
    len: u64,
    total: u64,
    p: &mut Progress<'_>,
) -> Result<gio::Outcome, String> {
    let cancel = p.cancel;
    let tree = p.tree;
    let on_bytes = &mut *p.on_bytes;
    let mut on_prog = |done: u64| {
        let (reported, against) = match tree {
            Some(carried) => (carried + done, 0),
            None => (done, total),
        };
        on_bytes(reported, against);
    };
    gio::run_copy(src.as_os_str(), dst.as_os_str(), len, &mut on_prog, cancel)
}

fn verify_src_tree(
    req: &Request<'_>,
    src_named: &Path,
    p: &Progress<'_>,
) -> Result<Option<Metadata>, FleaError> {
    let held = if req.src.at != src_named
        && let Some(at_parent) = req.src.at.parent()
        && let Some(named_parent) = src_named.parent()
    {
        let held = fs::metadata(at_parent)
            .map_err(|e| from_io("copy", &req.src.named.to_string_lossy(), &e))?;
        check_parent(req.src.named, &held, fs::metadata(named_parent))?;
        Some(held)
    } else {
        None
    };
    if named_source_changed(req.src_meta, src_named) {
        return Err(torn_error(p, req.dst));
    }
    Ok(held)
}

fn named_source_changed(before: &Metadata, src_named: &Path) -> bool {
    match src_named.symlink_metadata() {
        Ok(now) => !now.is_file() || up::source_shape(&now) != up::source_shape(before),
        Err(_) => true,
    }
}

pub(super) fn preflight(req: &Request<'_>, p: &Progress<'_>) -> Result<(), FleaError> {
    if cancelled(p) {
        return Err(cancel_err(req.dst.named));
    }
    if let Err(e) = unheld::fault(req.dst.named, Kind::Entry) {
        return Err(refused_entry(&e, req.dst, p, req.src.at));
    }
    if req.dst.at.symlink_metadata().is_ok() {
        let e = io::Error::from_raw_os_error(libc::EEXIST);
        return Err(refused_entry(&e, req.dst, p, req.src.at));
    }
    Ok(())
}

fn refused_entry(e: &io::Error, dst: At<'_>, p: &Progress<'_>, src_at: &Path) -> FleaError {
    unheld::refused(Kind::Entry, e, dst, p.tree.is_some().then_some(src_at))
}

fn download_leftover(p: &mut Progress<'_>, held: &File, e: FleaError) -> FleaError {
    p.note_unverified_remnant();
    if let Some(path) = copystage::retained_folder(held) {
        return left_partial(p, &path, e);
    }
    e
}

// A child process cannot use our /proc/self/fd, so rewrite it to /proc/<pid>/fd.
fn child_path(path: &Path) -> PathBuf {
    match path.strip_prefix("/proc/self/fd") {
        Ok(rest) => PathBuf::from(format!("/proc/{}/fd", std::process::id())).join(rest),
        Err(_) => path.to_path_buf(),
    }
}

#[cfg(test)]
#[path = "gvfscopy_tests.rs"]
mod tests;
