use super::{
    cancel_err, cancelled, copy_err, keep_mtime, landed, mode_for_source, mtp, stamps,
    touch, At, Progress,
};
use super::proof::Proof;
use super::{kernel, space, stream};
use crate::backend::{
    copyread::{Reader, FUSE_MAGIC},
    copystage::Stage,
    regfile, renamecompat::RenameFail,
    unheld::{self, Kind},
};
use crate::error::{from_io, FleaError};
use crate::oflags::O_NOFOLLOW;
use std::fs::{File, Metadata};

#[path = "copydiscard.rs"]
mod discard;
pub(super) use discard::torn_error;
pub(super) use discard::{discard_copy, retain_unverified};
use discard::{retain_stage, unfinished};

pub(super) struct TreeFile<'a> {
    pub buffer: &'a mut Vec<u8>,
    pub learned: &'a mut space::Learned,
    pub source: Option<space::SourceFs>,
    pub dest_dev: Option<u64>,
}

use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

pub(super) fn copy_file_with(
    src: At,
    dst: At,
    total: u64,
    p: &mut Progress,
    inside: bool,
    tree: TreeFile<'_>,
) -> Result<(), FleaError> {
    // A symlink or non-regular file swapped in after the initial stat is refused here.
    let (r, src_meta) = regfile::open_if_regular_with_meta(src.at, O_NOFOLLOW)
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    stamps::note(src.named, &src_meta);
    // A file too large for this filesystem is refused before the destination is opened (EFBIG).
    let durable = p.durability.as_ref().is_some_and(|c| c.durable);
    let TreeFile {
        buffer,
        learned,
        source,
        dest_dev,
    } = tree;
    let cache = dest_dev.map(|dev| (&mut learned.space, dev, durable));
    let dest_magic = match space::precheck(dst, src_meta.len(), cache) {
        Ok(magic) => magic,
        // The size limit belongs to this one file, the free room to the whole drive.
        Err(refusal) => {
            return Err(if refusal == space::TOO_BIG {
                unheld::marked(dst.named, refusal)
            } else {
                copy_err(dst.named, &refusal)
            })
        }
    };
    let gvfs_route = super::gvfs::route_for(src.named, dst.named, src_meta.len());
    if let Some(result) = mtp::try_copy(src, &r, (&src_meta, dest_magic), dst, p) {
        learned.space.charge(src_meta.len());
        return result;
    }
    if let Some(route) = gvfs_route {
        // GVFS sources are always FUSE_MAGIC, so native downloads skip remote statfs on the source fd.
        let source_magic = if route == mtp::GvfsRoute::Download {
            Some(FUSE_MAGIC)
        } else {
            space::SourceFs::read(r.as_file(), src_meta.dev(), source).magic()
        };
        let mode = mode_for_source(source_magic, src_meta.permissions().mode(), false);
        if let Some(result) = super::gvfs::try_copy(
            super::gvfs::Request {
                route,
                src,
                source: &r,
                src_meta: &src_meta,
                dst,
                total,
                dest_magic,
                source_magic,
                mode,
                durable,
            },
            p,
        ) {
            learned.space.charge(src_meta.len());
            return result;
        }
    }
    // Issue 109: start with the source mode so umask can narrow it without exposing private bytes.
    let source_fs = space::SourceFs::read(r.as_file(), src_meta.dev(), source);
    learned.source = Some(source_fs);
    let source_magic = source_fs.magic();
    stamps::reads(source_magic, src_meta.dev());
    let mode = mode_for_source(source_magic, src_meta.permissions().mode(), false);
    let mut r = Reader::new(r, src_meta.len(), src_meta.blksize(), source_magic);
    // The bytes go to a hidden sibling, which takes the name only once they are whole; see copystage.rs.
    let (stage, mut w) = unheld::fault(dst.named, Kind::Entry)
        .and_then(|()| Stage::create(dst.at, dest_magic, mode, inside))
        .map_err(|e| unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at)))?;
    #[cfg(test)]
    crate::backend::durable::test_log("open-dest");
    let holes_kept = dest_magic.is_some_and(|magic| magic != FUSE_MAGIC);
    let mut prefix = (stage.settles_on_close() || stage.needs_named_proof()
        || stage.own_times() && p.manifest.is_some())
        .then(|| stream::Prefix::new(stream::sparse(&src_meta)));
    let fast = prefix.is_none()
        && !durable
        && src_meta.len() > 0
        && kernel::local(source_magic)
        && kernel::local(dest_magic)
        && !stream::test_uses_stream();
    let transfer = stream::Transfer {
        dst,
        meta: &src_meta,
        total,
        durable,
        fast,
        holes_kept,
        prefix: prefix.as_mut(),
    };
    let result = transfer.run(&mut r, &mut w, buffer, p);
    learned
        .space
        .charge(result.as_ref().map_or(src_meta.len(), |&(done, _)| done));
    let proof = prefix.map(stream::Prefix::finish);
    let (done, inflight) = match result {
        Ok(copied) => copied,
        Err(error) => {
            let (at, error) = match error {
                stream::Failure::Read(e) => (src, e),
                stream::Failure::Write(e) => (dst, e),
                stream::Failure::Sync(e) => {
                    note_file_failed(p);
                    (dst, e)
                }
            };
            let e = from_io("copy", &at.named.to_string_lossy(), &error);
            return Err(unfinished(p, dst, &stage, &w, proof.as_ref(), e, false));
        }
    };
    if cancelled(p) {
        return Err(unfinished(p, dst, &stage, &w, proof.as_ref(), cancel_err(dst.named), true));
    }
    w.flush().map_err(|error| {
        let e = from_io("copy", &dst.named.to_string_lossy(), &error);
        unfinished(p, dst, &stage, &w, proof.as_ref(), e, false)
    })?;
    // A source another program cut short or rewrote while it was read gives a torn copy.
    if r.changed(&src_meta, src.at) {
        return Err(unfinished(p, dst, &stage, &w, proof.as_ref(), torn_error(p, dst), true));
    }
    if super::gvfs::streams_with_mode(src.named, dst.named, src_meta.len(), dest_magic) {
        let _ = w.set_permissions(std::fs::Permissions::from_mode(mode));
    }
    // The copy carries the source mtime, best effort, so a copied tree still sorts by its own history.
    let refuses_times = dest_dev.is_some() && learned.no_times == dest_dev;
    if !refuses_times
        && !keep_mtime(&w, &src_meta)
        && dest_dev.is_some_and(|dev| kernel::server(dest_magic, dev))
    {
        learned.no_times = dest_dev;
    }
    // A local, pooled or mixed mount can keep tags for one file and not the next, so a refusal holds for the rest only where the mount type has no tags at all.
    let source_dev = src_meta.dev();
    if learned.no_tags.get(&source_dev) != Some(&true)
        && !crate::backend::tags::copy_tags_onto(src.at, &w)
        && kernel::server(source_magic, source_dev)
    {
        learned
            .no_tags
            .entry(source_dev)
            .or_insert_with(|| crate::backend::searchtags::dev_is_uniform_enotsup(source_dev));
    }
    commit_staged(
        Commit {
            src,
            dst,
            stage: &stage,
            done,
            len: src_meta.len(),
            total,
            durable,
            inflight,
            send_final_bytes: false,
            proof,
        },
        w,
        p,
    )
}

pub(super) struct Commit<'a> {
    pub src: At<'a>,
    pub dst: At<'a>,
    pub stage: &'a Stage,
    pub done: u64,
    pub len: u64,
    pub total: u64,
    pub durable: bool,
    pub inflight: bool,
    pub send_final_bytes: bool,
    pub proof: Option<Proof>,
}

pub(super) fn commit_staged(commit: Commit<'_>, w: File, p: &mut Progress) -> Result<(), FleaError> {
    // A batch_syncfs stick confirms 64 files with one syncfs, so a small file skips its own fsync.
    let batch = commit.durable && !commit.stage.settles_on_close()
        && p.durability.as_ref().is_some_and(|d| d.batch_syncfs);
    let synced = if commit.durable && (!batch || commit.inflight) {
        crate::backend::durable::fsync_file(&w)
    } else {
        Ok(())
    };
    let checked = commit.proof.as_ref().and_then(|proof| {
        if commit.stage.private_folder() {
            Some(proof.verify(Some(&w), commit.stage.at(), p.cancel))
        } else if commit.stage.needs_named_proof() {
            Some(proof.verify_stream(&w, commit.stage.at(), p.cancel, false))
        } else {
            None
        }
    });
    let interrupted = checked.as_ref().is_some_and(|result| {
        result.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::Interrupted)
    });
    if interrupted && commit.stage.needs_named_proof() && !p.for_move && cancelled(p) {
        if synced.is_err() {
            note_file_failed(p);
        }
        return Err(unfinished(p, commit.dst, commit.stage, &w, commit.proof.as_ref(), cancel_err(commit.dst.named), true));
    }
    if let Err(error) = synced {
        note_file_failed(p);
        let e = from_io("copy", &commit.dst.named.to_string_lossy(), &error);
        return Err(match checked {
            Some(Ok(meta)) => discard_copy(p, commit.dst, commit.stage, Some(&meta), commit.proof, e),
            Some(Err(_)) => retain_stage(p, commit.dst, commit.stage, e),
            None => unfinished(p, commit.dst, commit.stage, &w, commit.proof.as_ref(), e, false),
        });
    }
    let seen = match checked {
        Some(checked) => Ok(checked.map_err(|_| {
            let error = proof_error(p, commit.dst);
            retain_stage(p, commit.dst, commit.stage, error)
        })?),
        None => w.metadata(),
    };
    // Settling writes can take their final size and date on close.
    let settling = commit.stage.settles_on_close() || !p.for_move && p.manifest.is_none() && commit.stage.own_times();
    let written = landed::Written::of(&seen, settling, commit.stage.steady());
    // NFS keeps an open file whose part name goes as .nfs until it closes, so a named part closes before it takes the name.
    let w = if !batch && commit.stage.sibling_leaf().is_some() {
        if let Err(e) = landed::close_file(w) {
            let e = from_io("copy", &commit.dst.named.to_string_lossy(), &e);
            return Err(discard_after_close(p, &commit, seen.as_ref().ok(), e));
        }
        None
    } else {
        Some(w)
    };
    publish(p, &commit, &seen)?;
    let mut held = None;
    if batch {
        // A held file closes in a wave after its batch's syncfs, so only its fresh size is checked here.
        let checked = landed::await_landed(commit.dst.at, commit.len, p.cancel)
            .and_then(|meta| landed::matches_written(written, meta))
            .and_then(|meta| {
                let reader = w.as_ref().filter(|_| commit.stage.private_folder());
                landed::proved(commit.proof.as_ref(), commit.dst.at, reader, meta, p.cancel)
            });
        match checked {
            Ok(meta) => {
                super::remember_landed(p, &meta);
                held = Some(meta);
            }
            Err(e) => {
                note_file_failed(p);
                if commit.proof.is_some() {
                    return Err(landed::unverified(p, commit.dst, e));
                }
                let error = landed::land_failed(p, commit.dst, written, e);
                record_landed(p, commit.dst, written, None, None);
                return Err(error);
            }
        }
    }
    if commit.durable {
        report_landed(p, commit.dst, commit.done, commit.total);
    } else if commit.send_final_bytes {
        stream::report_bytes(p, commit.done, commit.total);
    }
    let result = match (w, p.durability.as_mut()) {
        (Some(w), Some(durability)) if batch => {
            durability.hold(w, if commit.inflight { 0 } else { commit.done });
            Ok(held)
        }
        (w, _) => landed::confirm(p, commit.len, commit.dst, w, written, commit.proof.as_ref()).map(Some),
    };
    if result.is_ok() || commit.proof.is_none() {
        let proof = commit.proof.filter(|_| commit.stage.own_times());
        record_landed(p, commit.dst, written, result.as_ref().ok().and_then(Option::as_ref), proof);
    }
    result?;
    if let Some(carried) = p.tree.as_mut() {
        *carried += commit.done;
    }
    Ok(())
}

fn note_file_failed(p: &mut Progress) {
    if let Some(durability) = p.durability.as_mut() {
        durability.note_file_failed();
    }
}

fn proof_error(p: &Progress, dst: At) -> FleaError {
    if cancelled(p) { cancel_err(dst.named) } else { torn_error(p, dst) }
}

// A tree copy reports its running total and no file size, so the bar tracks the whole tree.
pub(super) fn report_landed(p: &mut Progress, dst: At, done: u64, total: u64) {
    stream::report_bytes(p, done, total);
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
}

// The whole file takes its name; a name taken meanwhile, or one the drive refuses, answers as the create would have.
fn publish(p: &mut Progress, commit: &Commit, seen: &std::io::Result<Metadata>) -> Result<(), FleaError> {
    let Commit { src, dst, stage, .. } = *commit;
    let seen = seen.as_ref().ok();
    match stage.publish(dst.at, seen) {
        Ok(None) => Ok(()),
        Ok(Some(cleanup)) => {
            let mut error = super::copy_err(dst.named, "the download was published");
            super::cleanup_error(&mut error, &cleanup);
            if matches!(cleanup, crate::backend::undo::leafclaim::Refused::Kept(..)) {
                return Err(super::kept_cleanup(p, cleanup, error));
            }
            p.note_unverified_remnant();
            p.partial = stage.retained_folder();
            Err(error)
        }
        Err(failure) => {
            let e = match failure {
                RenameFail::Hard(e) | RenameFail::CopyEligible(e) => e,
                RenameFail::Linked(e) => {
                    p.note_unverified_remnant();
                    e
                }
            };
            let error = unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at));
            Err(discard_after_close(p, commit, seen, error))
        }
    }
}

// A close or rename can fail after another writer has changed the sibling.
fn discard_after_close(p: &mut Progress, commit: &Commit, seen: Option<&Metadata>, error: FleaError) -> FleaError {
    let Commit { dst, stage, .. } = *commit;
    if stage.needs_named_proof() {
        let checked = seen.zip(commit.proof.as_ref()).is_some_and(|(meta, proof)| {
            landed::proved(Some(proof), stage.at(), None, meta.clone(), p.cancel).is_ok()
        });
        if !checked {
            return retain_stage(p, dst, stage, error);
        }
    }
    discard_copy(p, dst, stage, seen, commit.proof, error)
}

// Taking its name moves a file's change time, so the record holds the file as it landed and not as it was open.
fn record_landed(
    p: &mut Progress, dst: At, written: landed::Written<'_>, landed: Option<&Metadata>, proof: Option<Proof>,
) {
    // A name another writer has by now is not recorded, so nothing here ever removes it.
    if let Some(writer) = p.manifest.as_mut()
        && let Some(meta) = landed.cloned().or_else(|| landed::still_written(written, dst.at))
    {
        writer.record_proved(dst.named, &meta, proof);
    }
}
