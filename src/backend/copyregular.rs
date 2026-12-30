use super::{
    cancel_err, cancelled, copy_err, keep_mtime, landed, left_partial, mode_for_source, mtp, stamps,
    touch, At, Progress,
};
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

pub(super) struct TreeFile<'a> {
    pub buffer: &'a mut Vec<u8>,
    pub learned: &'a mut space::Learned,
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
        let seen = w.metadata();
        left_half_written(
            p,
            self.dst,
            self.stage,
            seen,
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
    if let Some(result) = mtp::try_copy(src, &r, &src_meta, dst, p) {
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
    // From here the file exists: a cancel discards it, and every other failure goes through left_half_written or publish.
    let fast = !durable
        && src_meta.len() > 0
        && kernel::local(source_magic)
        && kernel::local(dest_magic)
        && !stream::test_uses_stream();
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
    learned
        .space
        .charge(result.as_ref().map_or(src_meta.len(), |&(done, _)| done));
    let (done, inflight) = result?;
    if cancelled(p) {
        let seen = w.metadata();
        drop(w);
        return Err(discard_copy(p, dst, &stage, seen, cancel_err(dst.named)));
    }
    w.flush().map_err(|e| target.failure(p, &w, dst, e))?;
    // A source another program cut short or rewrote while it was read gives a torn copy, so the copy goes and the item fails.
    if r.changed(&src_meta, src.at) {
        return Err(torn(p, dst, &stage, w));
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
}

pub(super) fn commit_staged(commit: Commit<'_>, w: File, p: &mut Progress) -> Result<(), FleaError> {
    let target = Target {
        dst: commit.dst,
        stage: commit.stage,
    };
    // A batch_syncfs stick confirms 64 files with one syncfs, so a small file skips its own fsync.
    let batch = commit.durable && !commit.stage.settles_on_close()
        && p.durability.as_ref().is_some_and(|d| d.batch_syncfs);
    if commit.durable && (!batch || commit.inflight) {
        crate::backend::durable::fsync_file(&w).map_err(|e| target.sync_failure(p, &w, e))?;
    }
    // Only a drive that finishes a file after its close, or dates it then, can show another length or date than the open file had.
    // Everywhere else that is an edit. A move and a copy with records want the date on SMB as well.
    let settling = commit.stage.settles_on_close() || !p.for_move && p.manifest.is_none() && commit.stage.own_times();
    let seen = w.metadata();
    let written = landed::Written::of(&seen, settling);
    // NFS keeps an open file whose part name goes as .nfs until it closes, so a named part closes before it takes the name.
    let w = if !batch && commit.stage.sibling_leaf().is_some() {
        if let Err(e) = landed::close_file(w) {
            let e = from_io("copy", &commit.dst.named.to_string_lossy(), &e);
            return Err(left_half_written(p, commit.dst, commit.stage, seen, e));
        }
        None
    } else {
        Some(w)
    };
    publish(p, commit.src, commit.dst, commit.stage, &seen)?;
    let mut held = None;
    if batch {
        // A held file closes in a wave after its batch's syncfs, so only its fresh size is checked here.
        let checked = landed::await_landed(commit.dst.at, commit.len, p.cancel)
            .and_then(|meta| landed::matches_written(written, meta));
        match checked {
            Ok(meta) => {
                super::remember_landed(p, &meta);
                held = Some(meta);
            }
            Err(e) => {
                if let Some(durability) = p.durability.as_mut() {
                    durability.note_file_failed();
                }
                let error = landed::land_failed(p, commit.dst, written, e);
                record_landed(p, commit.dst, written, None);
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
        (w, _) => landed::confirm(p, commit.len, commit.dst, w, written).map(Some),
    };
    record_landed(p, commit.dst, written, result.as_ref().ok().and_then(Option::as_ref));
    result?;
    if let Some(carried) = p.tree.as_mut() {
        *carried += commit.done;
    }
    Ok(())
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
    seen: std::io::Result<Metadata>,
    e: FleaError,
) -> FleaError {
    if stage.staged() {
        return discard_copy(p, dst, stage, seen, e);
    }
    record_partial(p, dst, stage, seen, e)
}

fn discard_copy(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    seen: std::io::Result<Metadata>,
    e: FleaError,
) -> FleaError {
    if stage.discard().is_ok() {
        return e;
    }
    record_partial(p, dst, stage, seen, e)
}

fn record_partial(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    seen: std::io::Result<Metadata>,
    e: FleaError,
) -> FleaError {
    let named = match stage.sibling_leaf() {
        Some(leaf) => dst.named.with_file_name(leaf),
        None => dst.named.to_path_buf(),
    };
    remember_open(p, stage, &seen);
    record_open(p, &named, seen);
    left_partial(p, &named, e)
}

// The open file is what Undo takes back. A private folder that stayed around its file is not that file, so nothing is remembered
// for it, and the error then says that Undo cannot remove it.
fn remember_open(p: &mut Progress, stage: &Stage, seen: &std::io::Result<Metadata>) {
    if let Ok(meta) = seen && !stage.private_folder() {
        super::remember_landed(p, meta);
    }
}

// Inside a tree the torn file is named and skipped like a refusal; at the top it is the item's own failure.
pub(super) fn torn_error(p: &Progress, dst: At) -> FleaError {
    unheld::marked(
        dst.named,
        if p.for_move {
            "changed during the move"
        } else {
            "changed during the copy"
        }
        .to_string(),
    )
}

fn torn(p: &mut Progress, dst: At, stage: &Stage, w: std::fs::File) -> FleaError {
    let e = torn_error(p, dst);
    let seen = w.metadata();
    drop(w);
    discard_copy(p, dst, stage, seen, e)
}

// The whole file takes its name; a name taken meanwhile, or one the drive refuses, answers as the create would have.
fn publish(p: &mut Progress, src: At, dst: At, stage: &Stage, seen: &std::io::Result<Metadata>) -> Result<(), FleaError> {
    stage.publish(dst.at).map_err(|failure| {
        let e = match failure {
            RenameFail::Hard(e) | RenameFail::CopyEligible(e) => e,
            RenameFail::Linked(e) => {
                p.note_unverified_remnant();
                e
            }
        };
        let error = unheld::refused(Kind::Entry, &e, dst, p.tree.is_some().then_some(src.at));
        if stage.discard().is_err()
            && let Some(leaf) = stage.sibling_leaf()
        {
            remember_open(p, stage, seen);
            return left_partial(p, &dst.named.with_file_name(leaf), error);
        }
        error
    })
}

// Taking its name moves a file's change time, so the record holds the file as it landed and not as it was open.
fn record_landed(p: &mut Progress, dst: At, written: landed::Written<'_>, landed: Option<&Metadata>) {
    // A name another writer has by now is not recorded, so nothing here ever removes it.
    if let Some(writer) = p.manifest.as_mut()
        && let Some(meta) = landed.cloned().or_else(|| landed::still_written(written, dst.at))
    {
        writer.record(dst.named, &meta);
    }
}

fn record_open(p: &mut Progress, named: &Path, seen: std::io::Result<Metadata>) {
    if let Some(writer) = p.manifest.as_mut() {
        match seen {
            Ok(meta) => writer.record(named, &meta),
            Err(_) => writer.overflow(),
        }
    }
}
