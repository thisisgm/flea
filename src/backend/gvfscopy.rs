// Native gio copy path for GVFS network mounts (sftp and smb-share), staged both ways.
use super::gio;
use super::mtp::{check_parent, gvfs_copy_route, gvfs_route, GvfsRoute};
use super::regular::{commit_staged, torn_error, Commit};
use super::stream::FIRST_CONFIRM_BYTES;
use super::{cancel_err, cancelled, copy_err, keep_mtime, left_partial, At, Progress};
use crate::backend::{
    copyread::FUSE_MAGIC,
    copystage::{self, Stage},
    opsreq::destdir,
    regfile::{self, RegularFile},
    unheld::{self, Kind},
};
use crate::error::{from_io, FleaError};
use crate::oflags::O_NOFOLLOW;
use std::fs::{self, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

#[path = "gvfscopy_up.rs"]
mod up;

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
    let stage = match copy_to_local_stage(&req, &src_named, dst_parent, p) {
        Ok(Some(stage)) => stage,
        Ok(None) => return None,
        Err(e) => return Some(Err(e)),
    };
    Some(finish_download(
        &req,
        &src_named,
        src_parent_held.as_ref(),
        stage,
        p,
    ))
}

fn finish_download(
    req: &Request<'_>,
    src_named: &Path,
    src_parent_held: Option<&Metadata>,
    stage: Stage,
    p: &mut Progress<'_>,
) -> Result<(), FleaError> {
    if cancelled(p) {
        return Err(discard_local_err(p, req.dst, &stage, cancel_err(req.dst.named)));
    }
    if let Some(held) = src_parent_held
        && let Some(named_parent) = src_named.parent()
        && let Err(e) = check_parent(req.src.named, held, fs::metadata(named_parent))
    {
        return Err(discard_local_err(p, req.dst, &stage, e));
    }
    let (staged, stage_meta) =
        regfile::open_if_regular_with_meta(stage.at(), O_NOFOLLOW).map_err(|e| {
            discard_local_err(
                p,
                req.dst,
                &stage,
                from_io("copy", &req.dst.named.to_string_lossy(), &e),
            )
        })?;
    let w = staged.into_inner();
    if up::source_changed(req.src_meta, req.source.as_file(), req.src.at)
        || named_source_changed(req.src_meta, src_named)
    {
        drop(w);
        return Err(discard_local_err(
            p,
            req.dst,
            &stage,
            torn_error(p, req.dst),
        ));
    }
    let len = req.src_meta.len();
    if stage_meta.len() != len {
        drop(w);
        return Err(discard_local_err(
            p,
            req.dst,
            &stage,
            copy_err(req.dst.named, super::landed::FILE_UNCONFIRMED),
        ));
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
) -> Result<Option<Stage>, FleaError> {
    let len = req.src_meta.len();
    for _ in 0..STAGE_TRIES {
        let dir_at = dst_parent.join(copystage::next_leaf());
        match fs::DirBuilder::new().mode(0o700).create(&dir_at) {
            Ok(()) => {}
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => continue,
            Err(e) => return Err(refused_entry(&e, req.dst, p, req.src.at)),
        }
        let held = super::open_dir(&dir_at)
            .map_err(|e| from_io("copy", &req.dst.named.to_string_lossy(), &e))?;
        let file_at = dir_at.join("part");
        let gio_dst = child_path(&file_at);
        let outcome = run_with_progress(src_named, &gio_dst, len, req.total, p);
        if matches!(outcome, Ok(gio::Outcome::Completed)) {
            return Ok(Some(Stage::existing_in_dir(dir_at, file_at, held, req.dest_magic)));
        }
        // Gio did not confirm creation. Only the empty directory we created can be taken back.
        let cleared = !matches!(outcome, Ok(gio::Outcome::Occupied))
            && copystage::clear_empty(&dir_at, &held).is_ok();
        let error = match outcome {
            Ok(gio::Outcome::NoGio) if cleared => return Ok(None),
            Ok(gio::Outcome::NoGio | gio::Outcome::Occupied) => torn_error(p, req.dst),
            Ok(gio::Outcome::Cancelled) => cancel_err(req.dst.named),
            Err(msg) => copy_err(req.dst.named, &msg),
            Ok(gio::Outcome::Completed) => unreachable!("completed downloads return their stage"),
        };
        if cleared {
            return Err(error);
        }
        p.note_unverified_remnant();
        let named = req.dst.named.with_file_name(dir_at.file_name().unwrap_or_default());
        return Err(left_partial(p, &named, error));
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

fn discard_local_err(p: &mut Progress<'_>, dst: At<'_>, stage: &Stage, e: FleaError) -> FleaError {
    if matches!(stage.discard(None), Ok(true)) {
        return e;
    }
    local_stage_leftover(p, dst, stage, e)
}

fn local_stage_leftover(p: &mut Progress<'_>, dst: At<'_>, stage: &Stage, e: FleaError) -> FleaError {
    match stage.sibling_leaf() {
        Some(leaf) => left_partial(p, &dst.named.with_file_name(leaf), e),
        None => e,
    }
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
