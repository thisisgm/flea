// Cross-device file moves in batches: per-file fsyncs as today, one folder confirm per batch.
use crate::backend::durable::{Durability, DIR_UNCONFIRMED};
use crate::backend::opsreq::{OpMsg, PROGRESS_EVERY};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use stage::{confirm_batch, finish_staged, rename_or_copy, stage_copy_file, StagedFile, StagedFinish};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

// 64 items keep one folder fsync per batch while bounding one unconfirmed batch.
pub(crate) const BATCH_ITEMS: usize = 64;
// Merge and undo confirm small fixed-disk batches per file so syncfs never stalls behind a busy writer.
pub(crate) const SYNCFS_MIN: usize = 32;

// Test builds only: force the copy path on one filesystem, so tests drive the batch without two mounts.
#[cfg(test)]
thread_local! {
    static FORCE_COPY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(test)]
pub(crate) fn force_copy() -> bool {
    FORCE_COPY.with(|v| v.get())
}
#[cfg(test)]
pub(crate) fn test_set_force_copy(force: bool) {
    FORCE_COPY.with(|v| v.set(force));
}
// Cleared on drop, so a failing test never leaks the copy path into the next one on its thread.
#[cfg(test)]
pub(crate) struct ForceCopyGuard;
#[cfg(test)]
impl ForceCopyGuard {
    pub(crate) fn hold() -> Self {
        test_set_force_copy(true);
        ForceCopyGuard
    }
}
#[cfg(test)]
impl Drop for ForceCopyGuard {
    fn drop(&mut self) {
        test_set_force_copy(false);
    }
}
#[cfg(not(test))]
pub(crate) fn force_copy() -> bool {
    false
}

// Test builds only: fail the source re-check, so the unverified-source arm drives without a sick filesystem.
#[cfg(test)]
thread_local! {
    static INSPECT_FAIL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}
// The errno the re-check answers with; 0 lets the real lstat run.
#[cfg(test)]
pub(crate) fn test_set_inspect_fail(errno: i32) {
    INSPECT_FAIL.with(|v| v.set(errno));
}
// Cleared on drop, so a failing test never leaks the failure into the next one on its thread.
#[cfg(test)]
pub(crate) struct InspectFailGuard;
#[cfg(test)]
impl InspectFailGuard {
    pub(crate) fn hold() -> Self {
        Self::hold_errno(EIO_ERRNO)
    }
    pub(crate) fn hold_errno(errno: i32) -> Self {
        test_set_inspect_fail(errno);
        InspectFailGuard
    }
}
#[cfg(test)]
impl Drop for InspectFailGuard {
    fn drop(&mut self) {
        test_set_inspect_fail(0);
    }
}

// ESTALE means the server dropped the handle, so the source is gone the same way ENOENT is.
pub(crate) const ESTALE: i32 = 116;
// EIO, the transient error a sick NFS or SMB mount answers an lstat with.
#[cfg(test)]
const EIO_ERRNO: i32 = 5;

// A transient lstat error answers EIO-shaped, the shape a sick NFS or SMB mount gives back.
pub(super) fn inspect_source(path: &Path) -> Result<ItemIdentity, std::io::Error> {
    #[cfg(test)]
    {
        let injected = INSPECT_FAIL.with(|v| v.get());
        if injected != 0 {
            return Err(std::io::Error::from_raw_os_error(injected));
        }
    }
    path.symlink_metadata().map(|meta| ItemIdentity::record(&meta))
}

// ENOENT or ESTALE means the bytes at the source name are already gone.
pub(super) fn source_gone(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(ESTALE)
}

// One landed copy waiting on its batch's folder confirm; the source is still whole.
pub(crate) struct PendingMove {
    index: usize,
    name: String,
    staged: StagedFile,
    manifest: Option<crate::backend::copymanifest::Writer>,
}

pub(crate) struct MoveBatch {
    pending: Vec<PendingMove>,
}

// What one moving item did: answered now, or copied and waiting on its batch's confirm.
pub(crate) enum MoveOutcome {
    Done(Result<(), FleaError>),
    Deferred,
}

#[derive(Default)]
pub(crate) struct CloseCounts {
    pub ok: usize,
    pub failed: usize,
    pub skipped: usize,
    pub cancelled: bool,
    pub kept_ok: usize,
}

#[path = "movebatch_stage.rs"]
mod stage;
#[path = "movebatch_merge.rs"]
pub(crate) mod merge_batch;
#[path = "movebatch_undo.rs"]
pub(crate) mod undo_batch;

#[cfg(test)]
#[path = "movebatch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "usbrca_tests.rs"]
mod usbrca_tests;

#[cfg(test)]
#[path = "movebatch_rclone_tests.rs"]
mod rclone_tests;

impl MoveBatch {
    pub(crate) fn new() -> Self {
        MoveBatch { pending: Vec::new() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    // A batch closes after BATCH_ITEMS items, so one folder fsync never covers an unbounded move.
    pub(crate) fn full(&self) -> bool {
        self.pending.len() >= BATCH_ITEMS
    }

    pub(crate) fn push(&mut self, item: PendingMove) {
        self.pending.push(item);
    }
}

// One terminal line per batched item, sent when its batch closes rather than when its copy landed.
fn send_item(tx: &Sender<OpMsg>, id: usize, index: usize, name: &str, ok: bool, err: &str) {
    let _ = tx.send(OpMsg::Item { id, index, name: name.to_string(), ok, err: err.to_string() });
}

// A copy the batch cannot finish, journaled as the partial one_item journals for any failed copy.
fn journal_partial(
    src: &Path,
    dst: &Path,
    source: &ItemIdentity,
    manifest: Option<crate::backend::copymanifest::Writer>,
    steps: &mut Vec<Step>,
    err: &mut FleaError,
) {
    let (manifest, loud) = crate::backend::copymanifest::finish_loud(manifest);
    if let Some(e) = loud {
        err.msg = crate::backend::ops::manifest_failed(&err.msg, &e);
    }
    match undo::copied_partial(src, dst, source.clone(), manifest) {
        Ok(step) => steps.push(step),
        Err(record) => err.msg = crate::backend::ops::unjournaled_partial(&err.msg, dst, &record.msg),
    }
}

// A same-filesystem rename answers at once; a cross-device copy stages into the batch.
pub(crate) fn land_move(
    item: super::opsreq::TransferItem<'_>,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    settled: &AtomicU64,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
    batch: &mut MoveBatch,
) -> MoveOutcome {
    let (src, dst) = (item.src, item.dst);
    match rename_or_copy(src, dst, force_copy()) {
        Ok(true) => {
            if let Some(parent) = dst.parent() { durability.touch(parent); }
            if let Some(parent) = src.parent() { durability.touch(parent); }
            match undo::moved(src, dst, item.source) {
                Ok(step) => {
                    steps.push(step);
                    MoveOutcome::Done(Ok(()))
                }
                Err(e) => MoveOutcome::Done(Err(e)),
            }
        }
        Ok(false) => stage_copy(item, cancel, tx, settled, steps, durability, batch),
        Err(e) => MoveOutcome::Done(Err(e)),
    }
}

// The copy half of land_move: copy with file fsync, then wait on the batch's confirm.
pub(crate) fn stage_copy(
    item: super::opsreq::TransferItem<'_>,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    settled: &AtomicU64,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
    batch: &mut MoveBatch,
) -> MoveOutcome {
    let super::opsreq::TransferItem { id, index, name, src, dst, source } = item;
    let mut last = Instant::now() - PROGRESS_EVERY;
    let mut sink = |done: u64, total: u64| {
        if last.elapsed() < PROGRESS_EVERY {
            return;
        }
        last = Instant::now();
        let _ = tx.send(OpMsg::Progress {
            id,
            index,
            name: name.to_string(),
            bytes: done,
            total,
            scanned: settled.load(Ordering::Relaxed),
        });
    };
    let manifest = crate::backend::copymanifest::writer_for_move(src, dst);
    match stage_copy_file(src, dst, source.clone(), cancel, &mut sink, None, manifest, durability) {
        Ok((staged, manifest)) => {
            batch.push(PendingMove { index, name: name.to_string(), staged, manifest });
            MoveOutcome::Deferred
        }
        Err(mut fail) => {
            if let Some(path) = fail.partial {
                journal_partial(src, &path, &source, fail.manifest, steps, &mut fail.error);
            }
            MoveOutcome::Done(Err(fail.error))
        }
    }
}

// A source edited or replaced while its copy waited on the batch: both names stay.
pub(crate) const BOTH_KEPT: &str = "changed during the move; both kept";

// A confirm the drive refused: every source stays whole and each copy journals as a partial.
fn journal_unconfirmed(
    batch: &mut MoveBatch,
    id: usize,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
) -> (CloseCounts, Vec<(PathBuf, ItemIdentity)>) {
    let mut counts = CloseCounts::default();
    let mut retry = Vec::new();
    for item in batch.pending.drain(..) {
        let mut err = FleaError {
            where_: "move".to_string(),
            path: item.staged.dst.to_string_lossy().to_string(),
            msg: DIR_UNCONFIRMED.to_string(),
        };
        journal_partial(&item.staged.src, &item.staged.dst, &item.staged.source, item.manifest, steps, &mut err);
        counts.failed += 1;
        retry.push((item.staged.src.clone(), item.staged.source.clone()));
        send_item(tx, id, item.index, &item.name, false, &err.msg);
    }
    (counts, retry)
}

// One staged copy becomes a move once its folder confirms, unless its source changed meanwhile.
fn finish_item(
    item: &PendingMove,
    id: usize,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
    counts: &mut CloseCounts,
    retry: &mut Vec<(PathBuf, ItemIdentity)>,
) {
    let s = &item.staged;
    match finish_staged(s, &item.name, durability) {
        StagedFinish::Moved => match undo::moved(&s.src, &s.dst, s.source.clone()) {
            Ok(step) => {
                steps.push(step);
                counts.ok += 1;
                counts.kept_ok += usize::from(super::merge::kept_name(&s.dst, &item.name));
                send_item(tx, id, item.index, &item.name, true, "");
            }
            Err(e) => {
                counts.failed += 1;
                retry.push((s.src.clone(), s.source.clone()));
                send_item(tx, id, item.index, &item.name, false, &e.msg);
            }
        },
        StagedFinish::Changed(reason) | StagedFinish::Unverified(reason) => {
            match undo::copied(&s.src, &s.dst, s.source.clone()) {
                Ok(step) => {
                    steps.push(step);
                    send_item(tx, id, item.index, &item.name, false, &reason);
                }
                Err(e) => send_item(tx, id, item.index, &item.name, false, &e.msg),
            }
            counts.failed += 1;
            retry.push((s.src.clone(), s.source.clone()));
        }
        StagedFinish::Gone(reason) => {
            send_item(tx, id, item.index, &item.name, false, &reason);
            counts.failed += 1;
            retry.push((s.src.clone(), s.source.clone()));
        }
        StagedFinish::Failed(crate::backend::copyfile::Unmoved { error, copy_to_undo, .. }) => {
            if copy_to_undo { steps.extend(undo::copied(&s.src, &s.dst, s.source.clone())); }
            counts.failed += 1;
            retry.push((s.src.clone(), s.source.clone()));
            send_item(tx, id, item.index, &item.name, false, &error.msg);
        }
    }
}

fn close_batch(
    batch: &mut MoveBatch,
    id: usize,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
    cancelled: bool,
) -> (CloseCounts, Vec<(PathBuf, ItemIdentity)>) {
    let mut counts = CloseCounts { cancelled, ..CloseCounts::default() };
    if batch.pending.is_empty() {
        return (counts, Vec::new());
    }
    let dsts: Vec<PathBuf> = batch.pending.iter().map(|item| item.staged.dst.clone()).collect();
    if confirm_batch(durability, &dsts).is_err() {
        let (mut counts, retry) = journal_unconfirmed(batch, id, tx, steps);
        counts.cancelled = cancelled;
        return (counts, retry);
    }
    let mut retry = Vec::new();
    for item in batch.pending.drain(..) {
        finish_item(&item, id, tx, steps, durability, &mut counts, &mut retry);
    }
    (counts, retry)
}

pub(crate) fn close_normal(
    batch: &mut MoveBatch,
    id: usize,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
) -> (CloseCounts, Vec<(PathBuf, ItemIdentity)>) {
    close_batch(batch, id, tx, steps, durability, false)
}

pub(crate) fn close_cancelled(
    batch: &mut MoveBatch,
    id: usize,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
    durability: &mut Durability,
) -> (CloseCounts, Vec<(PathBuf, ItemIdentity)>) {
    close_batch(batch, id, tx, steps, durability, true)
}
