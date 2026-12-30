// One top-level item of a transfer, copied or moved, with its journal step.
use super::{OpMsg, Pace};
use crate::backend::copyfile::{copy_seen, move_any, Progress};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Sender;

// A directory reports its tree's bytes so far and no total, and its partial journals in `steps` either way.
pub(super) fn one_item(
    item: super::TransferItem<'_>,
    moving: bool,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    (settled, pace): (&AtomicU64, &Pace),
    steps: &mut Vec<Step>,
    durability: &mut crate::backend::durable::Durability,
) -> Result<(), FleaError> {
    let super::TransferItem { id, index, name, src, dst, source } = item;
    // scanned is still 0 while the sweep counts, and the batch's own total from the moment it settles.
    let mut sink = |done: u64, total: u64| pace.report(tx, id, (index, name), (done, total), settled);
    durability.landed = None;
    // Every file a request copies by itself lands in one folder, so that folder's device is read once.
    if !moving && durability.learned.dest_dev.is_none() {
        durability.learned.dest_dev = crate::backend::opsreq::destdir::resolve_held_existing(dst)
            .ok()
            .and_then(|pinned| pinned.parent_path().and_then(|dir| dir.metadata().ok()))
            .map(|meta| meta.dev());
    }
    // The request's own look at the source answers for a file; a folder's list still takes its own.
    let file = source.is_file().then(|| source.len());
    let manifest = source.is_dir().then(|| durability.manifests.writer(src, dst)).flatten();
    let mut p = Progress { cancel, on_bytes: &mut sink, partial: None, tree: None, manifest, durability: Some(durability), for_move: moving, copied_entries: 0 };
    let mut outcome = if moving { move_any(src, dst, &mut p) } else { copy_seen(src, dst, &mut p, file) };
    pace.ended(index, name);
    match &mut outcome {
        // A move between drives is journaled as the copy it made, since another item can have its name by now. A plain rename
        // made none.
        Ok(()) if moving => steps.push(match p.durability.as_mut().and_then(|d| d.landed.take()) {
            Some(after) => undo::moved_with_identity(src, dst, source, after),
            None => undo::moved(src, dst, source)?,
        }),
        Ok(()) => {
            let landed = p.durability.as_mut().and_then(|d| d.landed.take());
            let created = landed.ok_or_else(|| unproven(dst))?;
            let folder = created.is_dir();
            let mut step = undo::copied_as(src, dst, source, created);
            if let Step::Copied { manifest, .. } = &mut step {
                *manifest = crate::backend::copymanifest::finish_complete(p.manifest.take(), dst, p.copied_entries);
                if folder && !manifest.as_ref().is_some_and(|handle| handle.has_records()) {
                    eprintln!("flea: {}: copied, but undo cannot take this copy back", dst.display());
                }
            }
            steps.push(step);
        }
        // The partial is this operation's, so it is journaled and undo removes it like any created path.
        Err(err) => {
            steps.extend(partial_step(src, source, &mut p, err));
        }
    }
    outcome
}

// What has the name now may be another program's, so a copy that could not be read as it landed gets no step.
pub(crate) fn unproven(dst: &Path) -> FleaError {
    super::op_err("copy", &dst.to_string_lossy(), "copied, but undo cannot take this copy back")
}

// The step for a copy that a failed transfer, duplicate or redo left behind, with its records. Only the copy that is known to be
// the one published gets a step. A folder that stopped partway, or that can hold an item nobody checked, gets one only with
// records, which leave that item out. Without a step the error says why.
pub(crate) fn partial_step(src: &Path, source: ItemIdentity, p: &mut Progress, err: &mut FleaError) -> Option<Step> {
    let path = p.partial.take()?;
    let (mut manifest, loud) = crate::backend::copymanifest::finish_loud(p.manifest.take());
    if let Some(e) = loud {
        err.msg = crate::backend::ops::manifest_failed(&err.msg, &e);
    }
    // A complete landing can keep a history entry even when its creation records could not be saved.
    if manifest.is_none() && p.copied_entries > 0 && !p.unverified_remnant() {
        manifest = crate::backend::copymanifest::finish_complete(None, &path, p.copied_entries);
    }
    let published = p.durability.as_mut().and_then(|d| d.landed.take());
    if published.is_none() && crate::backend::collide::cancelled(&err.msg) {
        return None;
    }
    let refused = match published.map(|was| (was, ItemIdentity::inspect(&path))) {
        Some((_, Err(record))) => record.msg,
        None => "the copy could not be read as it landed".to_string(),
        Some((was, Ok(now))) if !was.unchanged_for_move(&now) => "the destination changed".to_string(),
        Some((_, Ok(_))) if manifest.is_none() && p.unverified_remnant() => "there is no record of the items in it".to_string(),
        Some((_, Ok(created))) => {
            let mut step = undo::copied_as(src, &path, source, created);
            if let Step::Copied { manifest: records, .. } = &mut step {
                *records = manifest;
            }
            return Some(step);
        }
    };
    err.msg = crate::backend::ops::unjournaled_partial(&err.msg, &path, &refused);
    None
}

// A full batch closes where it stands; what it landed joins the tallies.
pub(super) fn close_open(batch: &mut crate::backend::movebatch::MoveBatch, id: usize, tx: &Sender<OpMsg>, steps: &mut Vec<Step>,
    durability: &mut crate::backend::durable::Durability, tallies: [&mut usize; 3], retry: &mut Vec<(PathBuf, ItemIdentity)>) -> crate::backend::movebatch::CloseCounts {
    let (closed, retried) = crate::backend::movebatch::close_normal(batch, id, tx, steps, durability);
    let [ok, failed, skipped] = tallies;
    *ok += closed.ok;
    *failed += closed.failed;
    *skipped += closed.skipped;
    retry.extend(retried);
    closed
}

// Deferred items join the merge counts only for the items the close reports ok.
pub(super) fn close_merged(closed: &crate::backend::movebatch::CloseCounts, merging: bool, merged_total: &mut usize, kept_total: &mut usize) {
    if merging {
        *merged_total += closed.ok;
        *kept_total += closed.kept_ok;
    }
}
