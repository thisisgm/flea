use super::{
    cancel_err, cancelled, copy_err, keep_mtime, landed, left_partial, mode_for_source, mtp, stamps,
    touch, At, Progress,
};
use super::{kernel, space, stream};
use crate::backend::{
    copyread::{Reader, FUSE_MAGIC},
    copystage::Stage,
    regfile,
    unheld::{self, Kind},
};
use crate::error::{from_io, FleaError};
use crate::oflags::O_NOFOLLOW;
use std::fs::File;

pub(super) struct TreeFile<'a> {
    pub buffer: &'a mut Vec<u8>,
    pub space: &'a mut space::Space,
    pub source: Option<space::SourceFs>,
    pub dest_dev: Option<u64>,
}

pub(super) struct Target<'a> {
    pub dst: At<'a>,
    stage: &'a Stage,
}

impl Target<'_> {
    pub(super) fn failure(
        &self,
        p: &mut Progress,
        w: &File,
        named: At,
        e: std::io::Error,
    ) -> FleaError {
        left_half_written(
            p,
            self.dst,
            self.stage,
            w,
            from_io("copy", &named.named.to_string_lossy(), &e),
        )
    }

    pub(super) fn sync_failure(&self, p: &mut Progress, w: &File, e: std::io::Error) -> FleaError {
        if let Some(durability) = p.durability.as_mut() {
            durability.note_file_failed();
        }
        self.failure(p, w, self.dst, e)
    }
}
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

pub(super) fn copy_file_with(
    src: At,
    dst: At,
    total: u64,
    p: &mut Progress,
    inside: bool,
    mut tree: Option<TreeFile<'_>>,
) -> Result<(), FleaError> {
    // A symlink or non-regular file swapped in after the initial stat is refused here.
    let (r, src_meta) = regfile::open_if_regular_with_meta(src.at, O_NOFOLLOW)
        .map_err(|e| from_io("copy", &src.named.to_string_lossy(), &e))?;
    stamps::note(src.named, &src_meta);
    // A file too large for this filesystem is refused before the destination is opened (EFBIG).
    let durable = p.durability.as_ref().is_some_and(|c| c.durable);
    let cache = tree
        .as_mut()
        .filter(|_| !durable)
        .and_then(|t| t.dest_dev.map(|dev| (&mut *t.space, dev)));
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
    if let Some(result) = mtp::try_copy(src, &r, &src_meta, dst, p) {
        return result;
    }
    // Issue 109: start with the source mode so umask can narrow it without exposing private bytes.
    let source_magic = space::SourceFs::read(
        r.as_file(),
        src_meta.dev(),
        tree.as_ref().and_then(|t| t.source),
    )
    .magic();
    let mode = mode_for_source(source_magic, src_meta.permissions().mode(), false);
    let mut r = Reader::new(r, src_meta.len(), source_magic);
    // The bytes go to a hidden sibling, which takes the name only once they are whole; see copystage.rs.
    let (stage, mut w) = unheld::fault(dst.named, Kind::Entry)
        .and_then(|()| Stage::create(dst.at, dest_magic, mode, inside))
        .map_err(|e| unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at)))?;
    #[cfg(test)]
    crate::backend::durable::test_log("open-dest");
    // From here the file exists: a cancel discards it, and every other failure goes through left_half_written or publish.
    let fast = !durable
        && src_meta.len() > 0
        && kernel::local(source_magic)
        && kernel::local(dest_magic)
        && !stream::test_uses_stream();
    let mut scratch = Vec::new();
    let buffer = tree.as_mut().map_or(&mut scratch, |t| &mut *t.buffer);
    let target = Target { dst, stage: &stage };
    let transfer = stream::Transfer {
        target: &target,
        source: src,
        meta: &src_meta,
        total,
        durable,
        fast,
        holes_kept: dest_magic.is_some_and(|magic| magic != FUSE_MAGIC),
    };
    let result = transfer.run(&mut r, &mut w, buffer, p);
    if let Some(tree) = tree {
        tree.space
            .charge(result.as_ref().map_or(src_meta.len(), |&(done, _)| done));
    }
    let (done, inflight) = result?;
    if cancelled(p) {
        drop(w);
        let _ = stage.discard();
        return Err(cancel_err(dst.named));
    }
    w.flush().map_err(|e| target.failure(p, &w, dst, e))?;
    // A source another program cut short or rewrote while it was read gives a torn copy, so the copy goes and the item fails.
    if r.changed(&src_meta, src.at) {
        return Err(torn(p, dst, &stage, w));
    }
    // The copy carries the source mtime, best effort, so a copied tree still sorts by its own history.
    keep_mtime(&w, &src_meta);
    crate::backend::tags::copy_tags_onto(src.at, &w);
    // A batch_syncfs stick confirms 64 files with one syncfs, so a small file skips its own fsync.
    let batch = durable && p.durability.as_ref().is_some_and(|d| d.batch_syncfs);
    if durable && (!batch || inflight) {
        crate::backend::durable::fsync_file(&w).map_err(|e| target.sync_failure(p, &w, e))?;
    }
    publish(p, src, dst, &stage)?;
    if batch {
        // A held file closes in a wave after its batch's syncfs, so only its fresh size is checked here.
        if let Err(e) = landed::await_landed(dst.at, src_meta.len(), p.cancel) {
            if let Some(durability) = p.durability.as_mut() {
                durability.note_file_failed();
            }
            record_open(p, dst.named, &w);
            return Err(left_partial(p, dst.named, e.error("copy", dst.named)));
        }
    }
    if durable {
        report_landed(p, dst, done, total);
    }
    record_open(p, dst.named, &w);
    if batch {
        if let Some(durability) = p.durability.as_mut() {
            durability.hold(w, if inflight { 0 } else { done });
        }
    } else {
        land(p, src_meta.len(), dst, w)?;
    }
    if let Some(carried) = p.tree.as_mut() {
        *carried += done;
    }
    Ok(())
}

// gvfs answers fsync and close before a WebDAV upload ends, so the file counts once close succeeds and a fresh stat shows all of it.
fn land(p: &mut Progress, len: u64, dst: At, w: std::fs::File) -> Result<(), FleaError> {
    let landed = landed::close_file(w)
        .map_err(landed::Unlanded::Failed)
        .and_then(|()| landed::await_landed(dst.at, len, p.cancel));
    landed.map_err(|e| left_partial(p, dst.named, e.error("copy", dst.named)))
}

// A tree copy reports its running total and no file size, so the bar tracks the whole tree.
pub(super) fn report_landed(p: &mut Progress, dst: At, done: u64, total: u64) {
    stream::report_bytes(p, done, total);
    if let Some(parent) = dst.named.parent() {
        touch(p, parent);
    }
}

// A hidden sibling goes as a cancel's does; an in-place file or a sibling that would not go stays for the journal.
fn left_half_written(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    w: &std::fs::File,
    e: FleaError,
) -> FleaError {
    if stage.staged() && stage.discard().is_ok() {
        return e;
    }
    let named = match stage.at().file_name() {
        Some(leaf) if stage.staged() => dst.named.with_file_name(leaf),
        _ => dst.named.to_path_buf(),
    };
    record_open(p, &named, w);
    left_partial(p, &named, e)
}

// Inside a tree the torn file is named and skipped like a refusal; at the top it is the item's own failure.
fn torn(p: &mut Progress, dst: At, stage: &Stage, w: std::fs::File) -> FleaError {
    let e = unheld::marked(
        dst.named,
        if p.for_move {
            "changed during the move"
        } else {
            "changed during the copy"
        }
        .to_string(),
    );
    if stage.discard().is_ok() {
        return e;
    }
    left_half_written(p, dst, stage, &w, e)
}

// The whole file takes its name; a name taken meanwhile, or one the drive refuses, answers as the create would have.
fn publish(p: &Progress, src: At, dst: At, stage: &Stage) -> Result<(), FleaError> {
    stage.publish(dst.at).map_err(|e| {
        let _ = stage.discard();
        unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at))
    })
}

// The identity is fstat'd off the still-open descriptor, so undo verifies what is on disk without a later sweep.
fn record_open(p: &mut Progress, named: &Path, w: &std::fs::File) {
    if let Some(writer) = p.manifest.as_mut() {
        match w.metadata() {
            Ok(meta) => writer.record(named, &meta),
            Err(_) => writer.overflow(),
        }
    }
}
