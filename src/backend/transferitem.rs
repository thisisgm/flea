// One top-level item of a transfer, copied or moved, with its journal step.
use super::{OpMsg, Pace};
use crate::backend::collide::{identity_in, Table};
use crate::backend::copyfile::{copy_seen, move_any, Progress};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Sender;

// A directory reports its tree's bytes so far and no total, and its partial journals in `steps` either way.
pub(super) fn one_item(
    item: super::TransferItem<'_>,
    moving: bool,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    (settled, pace, table): (&AtomicU64, &Pace, &Table),
    steps: &mut Vec<Step>,
    durability: &mut crate::backend::durable::Durability,
) -> Result<(), FleaError> {
    let super::TransferItem { id, index, name, src, dst, source } = item;
    // scanned is still 0 while the sweep counts, and the batch's own total from the moment it settles.
    let mut sink = |done: u64, total: u64| pace.report(tx, id, (index, name), (done, total), settled);
    durability.landed = None;
    // Every file a request copies by itself lands in one folder, so that folder's device is read once.
    if !moving && durability.learned.dest_dev.is_none() {
        durability.learned.dest_dev = dst.parent().and_then(|dir| dir.metadata().ok()).map(|meta| meta.dev());
    }
    // The request's own look at the source answers for a file; a folder's list still takes its own.
    let file = source.is_file().then(|| source.len());
    let manifest = source.is_dir().then(|| durability.manifests.writer(src, dst)).flatten();
    let mut p = Progress { cancel, on_bytes: &mut sink, partial: None, tree: None, manifest, durability: Some(durability), for_move: moving };
    let mut outcome = if moving { move_any(src, dst, &mut p) } else { copy_seen(src, dst, &mut p, file) };
    pace.ended(index, name);
    match &mut outcome {
        Ok(()) if moving => steps.push(undo::moved(src, dst, source)?),
        Ok(()) => {
            let landed = p.durability.as_mut().and_then(|d| d.landed.take());
            let created = landed.map_or_else(|| identity_in(dst, table), Ok)?;
            let folder = source.is_dir();
            let mut step = undo::copied_as(src, dst, source, created);
            if let Step::Copied { manifest, .. } = &mut step {
                *manifest = crate::backend::copymanifest::finish_complete(p.manifest.take())
                    .or_else(|| folder.then(|| crate::backend::copymanifest::Handle::unrecorded(dst)));
            }
            steps.push(step);
        }
        // The partial is this operation's, so it is journaled and undo removes it like any created path.
        Err(err) => {
            if let Some(path) = p.partial.take() {
                let (manifest, loud) = crate::backend::copymanifest::finish_loud(p.manifest.take());
                if let Some(e) = loud {
                    err.msg = crate::backend::ops::manifest_failed(&err.msg, &e);
                }
                let published = p.durability.as_mut().and_then(|d| d.landed.take());
                let created = ItemIdentity::inspect(&path);
                match (published, created) {
                    (Some(was), Ok(now)) if !was.unchanged_for_move(&now) => {
                        err.msg = crate::backend::ops::unjournaled_partial(&err.msg, &path, "the destination changed");
                    }
                    (_, Ok(created)) => {
                        let folder = created.is_dir();
                        let mut step = undo::copied_as(src, &path, source, created);
                        if let Step::Copied { manifest: records, .. } = &mut step {
                            *records = manifest.or_else(|| folder.then(|| crate::backend::copymanifest::Handle::unrecorded(&path)));
                        }
                        steps.push(step);
                    }
                    (_, Err(record)) => err.msg = crate::backend::ops::unjournaled_partial(&err.msg, &path, &record.msg),
                }
            }
        }
    }
    outcome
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
