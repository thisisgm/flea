// Native GIO transfers for GVFS network mounts (sftp and smb-share), staged both ways.
use super::gio;
use super::mtp::{check_parent, gvfs_copy_route, gvfs_route, GvfsRoute};
use super::proof::Proof;
use super::regular::{commit_staged, discard_copy, retain_unverified, torn_error, Commit};
use super::stream::FIRST_CONFIRM_BYTES;
use super::{cancel_err, cancelled, copy_err, keep_mtime, At, Progress};
use crate::backend::{
    copyread::FUSE_MAGIC,
    copystage::{self, Stage},
    durable::fat_magic_is_durable,
    extclass::magic_is_network,
    opsreq::destdir,
    regfile::RegularFile,
    unheld::{self, Kind},
};
use crate::error::{from_io, FleaError};
use std::fs::{self, File, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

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
            // Filesystems with synthetic directory permissions cannot promise a private stage.
            if !copystage::stages(req.dest_magic)
                || req.dest_magic.is_some_and(|magic| fat_magic_is_durable(magic) || magic_is_network(magic))
            {
                return None;
            }
            download(req, dst_parent, p)
        }
        GvfsRoute::Upload => {
            // A helper-created upload cannot give Move a held writer or protect a private
            // file's mode if the server stops before applying the source metadata.
            if p.for_move
                || req.mode & 0o044 != 0o044
                || req.src_meta.permissions().mode() & 0o7777 != req.mode
            {
                return None;
            }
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
    let (stage, mut file) = match local_stage(&req, dst_parent, p) {
        Ok(stage) => stage,
        Err(e) => return Some(Err(e)),
    };
    let len = req.src_meta.len();
    let mut output = output::Download::new(len);
    let cancel = p.cancel;
    let outcome = gio::run_cat(src_named.as_os_str(), &mut |bytes| {
        let done = output.write(&mut file, bytes)?;
        super::stream::report_bytes(p, done.min(len.saturating_sub(1)), req.total);
        Ok(())
    }, cancel);
    let no_gio = matches!(outcome, Ok(gio::Outcome::NoGio));
    let error = if cancelled(p) {
        Some(cancel_err(req.dst.named))
    } else {
        match outcome {
            Ok(gio::Outcome::Completed) => None,
            Ok(gio::Outcome::Cancelled) => Some(cancel_err(req.dst.named)),
            Ok(gio::Outcome::Occupied | gio::Outcome::NoGio) => Some(unheld::marked(
                req.dst.named, "could not start gio".into(),
            )),
            Err(msg) => Some(copy_err(req.dst.named, &msg)),
        }
    };
    let proof = output.proof();
    let stage_meta = match proof.verify(Some(&file), stage.at(), p.cancel) {
        Ok(meta) => meta,
        Err(_) => {
            let error = if cancelled(p) { cancel_err(req.dst.named) } else {
                error.unwrap_or_else(|| torn_error(p, req.dst))
            };
            return Some(Err(retain_unverified(p, stage.reported_folder(), error)));
        }
    };
    if let Some(error) = error {
        let rejected = discard_copy(p, req.dst, &stage, Some(&stage_meta), Some(proof), error);
        if no_gio && !cancelled(p) && rejected.where_ == unheld::UNHELD {
            return None;
        }
        return Some(Err(rejected));
    }
    Some(finish_download(&req, &src_named, src_parent_held.as_ref(), (stage, file, stage_meta, proof), p))
}

fn finish_download(
    req: &Request<'_>,
    src_named: &Path,
    src_parent_held: Option<&Metadata>,
    (stage, w, stage_meta, proof): (Stage, File, Metadata, Proof),
    p: &mut Progress<'_>,
) -> Result<(), FleaError> {
    let reject = |p: &mut Progress<'_>, error| discard_copy(p, req.dst, &stage, Some(&stage_meta), Some(proof), error);
    if cancelled(p) {
        return Err(reject(p, cancel_err(req.dst.named)));
    }
    if let Some(held) = src_parent_held
        && let Some(named_parent) = src_named.parent()
        && let Err(e) = check_parent(req.src.named, held, fs::metadata(named_parent))
    {
        return Err(reject(p, e));
    }
    if up::source_changed(req.src_meta, req.source.as_file(), req.src.at)
        || named_source_changed(req.src_meta, src_named)
    {
        return Err(reject(p, torn_error(p, req.dst)));
    }
    let len = req.src_meta.len();
    if stage_meta.len() != len {
        return Err(reject(p, copy_err(req.dst.named, super::landed::FILE_UNCONFIRMED)));
    }
    if !stage.still_written(Some(&stage_meta)) {
        return Err(reject(p, torn_error(p, req.dst)));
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
            proof: Some(proof),
        },
        w,
        p,
    )
}

fn local_stage(req: &Request<'_>, dst_parent: &Path, p: &mut Progress<'_>) -> Result<(Stage, File), FleaError> {
    for _ in 0..STAGE_TRIES {
        let leaf = copystage::download_leaf();
        let dir_at = dst_parent.join(&leaf);
        match fs::DirBuilder::new().mode(0o700).create(&dir_at) {
            Ok(()) => {}
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => continue,
            Err(e) => return Err(refused_entry(&e, req.dst, p, req.src.at)),
        }
        let io_error = |e| from_io("copy", &req.dst.named.to_string_lossy(), &e);
        let held = super::open_dir(&dir_at).map_err(|e| {
            retain_unverified(p, Some(destdir::spelled(&dir_at).into_owned()), io_error(e))
        })?;
        // SAFETY: geteuid takes no arguments and returns the effective uid of this process.
        let uid = unsafe { libc::geteuid() };
        let safe = held.metadata().is_ok_and(|meta| {
            // A setgid parent can pass its setgid bit to an otherwise private directory.
            meta.is_dir() && meta.uid() == uid && meta.mode() & 0o5777 == 0o700
        });
        if !safe {
            return Err(retain_unverified(p, Some(destdir::spelled(&dir_at).into_owned()),
                copy_err(req.dst.named, "the download staging folder is not private")));
        }
        let file_at = super::held_path(&held).join("part");
        let file = fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600)
            .open(&file_at).map_err(|e| retain_unverified(p, copystage::retained_folder(&held), io_error(e)))?;
        return Ok((Stage::existing_in_dir(dir_at, file_at, held, req.dest_magic), file));
    }
    Err(copy_err(req.dst.named, "could not reserve a temporary file"))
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

#[cfg(test)]
#[path = "gvfscopy_tests.rs"]
mod tests;
