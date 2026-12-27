// Shared staging, confirmation, and source-verification helpers for cross-device move batches.
use super::{inspect_source, source_gone, BOTH_KEPT, SYNCFS_MIN};
use crate::backend::copyfile::{copy_any, finish_move, stamps, sync, Progress, Unmoved};
use crate::backend::copymanifest::Writer;
use crate::backend::durable::{Durability, DIR_UNCONFIRMED};
use crate::backend::renamecompat::{try_rename_noreplace, RenameFail};
use crate::backend::undo::ItemIdentity;
use crate::error::{from_io, FleaError};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

// One cross-device regular-file copy waiting on its batch's confirm.
pub(crate) struct StagedFile {
    pub(crate) src: PathBuf,
    pub(crate) dst: PathBuf,
    pub(crate) source: ItemIdentity,
    pub(crate) seen: Option<stamps::Stamps>,
}

// Failure details when staging a cross-device copy stops before landing.
pub(crate) struct CopyFail {
    pub(crate) error: FleaError,
    pub(crate) partial: Option<PathBuf>,
    pub(crate) manifest: Option<Writer>,
    pub(crate) unverified_remnant: bool,
}

// Outcome of verifying and removing one staged source after its batch confirmed.
pub(crate) enum StagedFinish {
    Moved,
    Changed(String),
    Gone(String),
    Unverified(String),
    Failed(Unmoved),
}

// True when path lives on a FUSE or network mount where an extra source lstat costs an RTT.
pub(crate) fn is_remote_mount(path: &Path, mounts: &str) -> bool {
    crate::backend::iomount::is_remote(path, mounts)
        || crate::backend::fsinfo::magic_of(path) == Some(crate::backend::copyread::FUSE_MAGIC)
}

// Tries a same-fs no-clobber rename; returns Ok(true) if renamed, Ok(false) if copy is needed.
pub(crate) fn rename_or_copy(src: &Path, dst: &Path, force: bool) -> Result<bool, FleaError> {
    try_rename_or_copy(src, dst, force, &mut true)
}

fn try_rename_or_copy(src: &Path, dst: &Path, force: bool, retry_safe: &mut bool) -> Result<bool, FleaError> {
    if force {
        return Ok(false);
    }
    match try_rename_noreplace(src, dst) {
        Ok(()) => Ok(true),
        Err(RenameFail::CopyEligible(_)) => Ok(false),
        Err(RenameFail::Hard(e)) => Err(from_io("rename", &dst.to_string_lossy(), &e)),
        Err(RenameFail::Linked(e)) => {
            *retry_safe = false;
            Err(from_io("rename", &dst.to_string_lossy(), &e))
        }
    }
}

// Tries a same-fs no-clobber rename (Ok(None)), or opens a durability handle and stages a copy (Ok(Some)).
#[allow(clippy::too_many_arguments)]
pub(crate) fn rename_or_stage<'a>(
    src: &Path,
    dst: &Path,
    source: ItemIdentity,
    force: bool,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(u64, u64),
    carried: Option<&mut u64>,
    before_copy: impl FnOnce() -> Result<&'a mut Durability, FleaError>,
) -> Result<Option<StagedFile>, Box<CopyFail>> {
    let mut retry_safe = true;
    match try_rename_or_copy(src, dst, force, &mut retry_safe) {
        Ok(true) => return Ok(None),
        Ok(false) => {}
        Err(error) => return Err(Box::new(CopyFail { error, partial: None, manifest: None, unverified_remnant: !retry_safe })),
    }
    let durability = before_copy()
        .map_err(|error| Box::new(CopyFail { error, partial: None, manifest: None, unverified_remnant: false }))?;
    stage_copy_file(src, dst, source, cancel, sink, carried, None, durability)
        .map(|(staged, _)| Some(staged))
}

// Copies one regular file for a move and captures its stamps, partial path, and manifest.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage_copy_file(
    src: &Path,
    dst: &Path,
    source: ItemIdentity,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(u64, u64),
    carried: Option<&mut u64>,
    manifest: Option<Writer>,
    durability: &mut Durability,
) -> Result<(StagedFile, Option<Writer>), Box<CopyFail>> {
    let mut p = Progress {
        cancel,
        on_bytes: sink,
        partial: None,
        tree: carried.as_deref().copied(),
        manifest,
        durability: Some(durability),
        for_move: true,
    };
    let outcome = copy_any(src, dst, &mut p);
    if let Some(total) = carried {
        *total = p.tree.unwrap_or(*total);
    }
    let (partial, seen, manifest) = (p.partial.take(), stamps::take(), p.manifest.take());
    let unverified_remnant = p.unverified_remnant();
    drop(p);
    match outcome {
        Ok(()) => Ok((
            StagedFile {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                source,
                seen,
            },
            manifest,
        )),
        Err(error) => Err(Box::new(CopyFail { error, partial, manifest, unverified_remnant })),
    }
}

// Confirms a batch's landed copies once; held files settle first so sources go after the bytes.
pub(crate) fn confirm_batch(durability: &mut Durability, dsts: &[PathBuf]) -> Result<(), FleaError> {
    if sync::settle(Some(durability), dsts).is_err() {
        let first = dsts.first().map(|dst| dst.to_string_lossy().to_string()).unwrap_or_default();
        return Err(FleaError { where_: "move".to_string(), path: first, msg: DIR_UNCONFIRMED.to_string() });
    }
    Ok(())
}

// Merge and undo confirm: per file below SYNCFS_MIN on fixed disks, batch confirm otherwise.
pub(crate) fn confirm_run(durability: &mut Durability, dsts: &[PathBuf]) -> Result<(), FleaError> {
    if durability.durable || durability.rclone || dsts.len() >= SYNCFS_MIN {
        return confirm_batch(durability, dsts);
    }
    for dst in dsts {
        confirm_batch(durability, std::slice::from_ref(dst))?;
    }
    Ok(())
}

// Verifies one staged source still matches its copy and removes it after the batch confirmed.
pub(crate) fn finish_staged(
    item: &StagedFile,
    name: &str,
    durability: &mut Durability,
) -> StagedFinish {
    match inspect_source(&item.src) {
        Ok(current) if item.source.unchanged_for_move(&current) => {}
        Ok(_) => return StagedFinish::Changed(BOTH_KEPT.to_string()),
        Err(e) if source_gone(&e) => {
            return StagedFinish::Gone(format!(
                "{name} was gone before the move finished; the copy stays"
            ));
        }
        Err(e) => {
            return StagedFinish::Unverified(format!(
                "could not verify {name}: {}; both kept",
                crate::error::io_message(&e)
            ));
        }
    }
    match finish_move(&item.src, &item.dst, item.seen.as_ref(), Some(&mut *durability)) {
        Ok(()) => {
            #[cfg(test)]
            crate::backend::durable::test_log("remove");
            if let Some(parent) = item.src.parent() {
                durability.touch(parent);
            }
            StagedFinish::Moved
        }
        Err(e) => StagedFinish::Failed(e),
    }
}
