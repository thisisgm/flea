use super::gio::{run_mtp_copy, MtpError, Outcome};
use super::{cancel_err, cancelled, copy_err, landed, report_landed, At, Progress};
use crate::backend::collide::MTP_LEFTOVER;
use crate::error::FleaError;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[path = "mtpuri.rs"]
mod uri;
pub(super) use uri::{gvfs_copy_route, gvfs_route, uses_gio, GvfsRoute};

pub(super) fn try_copy(
    src: At<'_>,
    source: &crate::backend::regfile::RegularFile,
    (meta, dest_magic): (&Metadata, Option<i64>),
    dst: At<'_>,
    progress: &mut Progress<'_>,
) -> Option<Result<(), FleaError>> {
    if !uses_gio(src.named, dst.named) {
        return None;
    }
    let source = source.as_file();
    // A local alias of an MTP source still shares the FUSE device and must not enter native push.
    let parent = dst.at.parent().expect("MTP file has a parent");
    let held = fs::metadata(parent);
    if held.as_ref().is_ok_and(|dir| dir.dev() == meta.dev())
        && crate::backend::fsinfo::magic_of(&super::held_path(source))
            == Some(crate::backend::copyread::FUSE_MAGIC)
    {
        return None;
    }
    let needs_proof = progress.manifest.is_some() && dest_magic.is_some_and(crate::backend::copymanifest::own_times);
    Some(copy(source, meta, dst, parent, (held, needs_proof), progress))
}

pub(super) fn parent_error(path: &Path, error: &io::Error) -> FleaError {
    copy_err(
        path,
        &format!("could not check the destination folder: {error}"),
    )
}

pub(super) fn check_parent(
    path: &Path,
    held: &Metadata,
    current: io::Result<Metadata>,
) -> Result<(), FleaError> {
    let current = current.map_err(|e| parent_error(path, &e))?;
    if (held.dev(), held.ino()) != (current.dev(), current.ino()) {
        return Err(copy_err(
            path,
            "the destination folder moved during the copy",
        ));
    }
    Ok(())
}

fn with_leftover(progress: &mut Progress<'_>, mut error: FleaError) -> FleaError {
    progress.note_unverified_remnant();
    error.msg = format!("{}{MTP_LEFTOVER}{:?}.", error.msg, error.path);
    error
}

fn with_uncertain_leftover(progress: &mut Progress<'_>, mut error: FleaError) -> FleaError {
    progress.note_unverified_remnant();
    error
        .msg
        .push_str(". An incomplete copy may remain in the destination folder or the moved folder.");
    error
}

fn copy(
    source: &File,
    before: &Metadata,
    dst: At<'_>,
    parent: &Path,
    (held, needs_proof): (io::Result<Metadata>, bool),
    progress: &mut Progress<'_>,
) -> Result<(), FleaError> {
    if cancelled(progress) {
        return Err(cancel_err(dst.named));
    }
    let uri = uri::target_uri(dst.named)
        .ok_or_else(|| copy_err(dst.named, "invalid MTP destination path"))?;
    let held = held.map_err(|e| parent_error(dst.named, &e))?;
    let named = crate::backend::opsreq::destdir::spelled(dst.named);
    let named_parent = named.parent().expect("MTP file has a named parent");
    // GVFS MTP takes a URI, so check its parent before and after GIO and confirm landing through the held tree path.
    check_parent(dst.named, &held, fs::metadata(named_parent))?;
    // GVFS opens the source in its own process, so give it the backend's pinned regular-file descriptor.
    let source_path = format!("/proc/{}/fd/{}", std::process::id(), source.as_raw_fd());
    // A failed or cancelled GIO upload cannot prove ownership of the target name, so leave it alone.
    let outcome = match run_mtp_copy(&source_path, &uri, progress.cancel) {
        Ok(outcome) => outcome,
        Err(MtpError::Start(msg)) => return Err(copy_err(dst.named, &msg)),
        Err(MtpError::Run(msg)) => return Err(with_leftover(progress, copy_err(dst.named, &msg))),
    };
    match outcome {
        Outcome::Occupied => return Err(copy_err(dst.named, "the destination already exists")),
        Outcome::Cancelled => return Err(with_leftover(progress, cancel_err(dst.named))),
        Outcome::Completed | Outcome::NoGio => {}
    }
    check_parent(dst.named, &held, fs::metadata(parent))
        .map_err(|e| with_uncertain_leftover(progress, e))?;
    check_parent(dst.named, &held, fs::metadata(named_parent))
        .map_err(|e| with_uncertain_leftover(progress, e))?;
    let after = source.metadata().map_err(|e| {
        with_leftover(progress, copy_err(
            dst.named,
            &format!("could not recheck the source file: {e}"),
        ))
    })?;
    let shape = |m: &Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if shape(before) != shape(&after) {
        return Err(with_leftover(progress, copy_err(
            dst.named,
            "the source file changed during copy",
        )));
    }
    let len = before.len();
    let meta = landed::await_landed(dst.at, len, progress.cancel)
        .map_err(|e| with_leftover(progress, e.error("copy", dst.named)))?;
    let mut proof = None;
    if needs_proof {
        let checked = super::proof::Proof::compare(source, dst.at, len, progress.cancel)
            .ok().filter(|(_, checked)| {
                use crate::backend::undo::ItemIdentity;
                ItemIdentity::record(&meta).unchanged_for_move(&ItemIdentity::record(checked))
                    && source.metadata().is_ok_and(|now| shape(before) == shape(&now))
            });
        let Some((verified, _)) = checked else {
            let reason = if cancelled(progress) { landed::Unlanded::Cancelled } else { landed::Unlanded::Replaced };
            return Err(landed::unverified(progress, dst, reason));
        };
        proof = Some(verified);
    }
    super::remember_landed(progress, &meta);
    if let Some(writer) = progress.manifest.as_mut() {
        writer.record_proved(dst.named, &meta, proof);
    }
    report_landed(progress, dst, len, len);
    if let Some(carried) = progress.tree.as_mut() {
        *carried += len;
    }
    Ok(())
}

#[cfg(test)]
#[path = "mtpcopy_tests.rs"]
mod tests;
