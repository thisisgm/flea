// How a copied file that did not finish goes: only the file this copy wrote, never another item that has its name by now.
use super::{At, FleaError, Progress, Stage};
use crate::backend::copyfile::{left_partial, remember_landed, root::set_aside};
use crate::backend::unheld;
use std::fs::{File, Metadata};
use std::path::Path;

// A hidden sibling goes as a cancel's does; an in-place file or a sibling that would not go stays for the journal.
pub(super) fn left_half_written(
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

// `seen` is the open file. Its caller holds it open until this returns, so its number cannot go to another file meanwhile.
pub(super) fn discard_copy(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    seen: std::io::Result<Metadata>,
    e: FleaError,
) -> FleaError {
    match stage.discard(seen.as_ref().ok()) {
        Ok(true) => e,
        Ok(false) => leave_theirs(p, stage, e),
        Err(_) => record_partial(p, dst, stage, seen, e),
    }
}

// The name holds an item this copy did not write, so nothing here or in the journal names it for removal.
pub(super) fn leave_theirs(p: &mut Progress, stage: &Stage, mut e: FleaError) -> FleaError {
    p.note_unverified_remnant();
    if stage.sibling_leaf().is_some() && !stage.private_folder() {
        // Make the retained item distinguishable from this copy's staging names.
        let (_, failed) = set_aside(stage.at());
        if let Some(why) = failed {
            e.msg.push_str(&why);
        }
    }
    e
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
pub(super) fn remember_open(p: &mut Progress, stage: &Stage, seen: &std::io::Result<Metadata>) {
    if let Ok(meta) = seen && !stage.private_folder() {
        remember_landed(p, meta);
    }
}

// Inside a tree the torn file is named and skipped like a refusal; at the top it is the item's own failure.
pub(in crate::backend::copyfile) fn torn_error(p: &Progress, dst: At) -> FleaError {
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

pub(super) fn torn(p: &mut Progress, dst: At, stage: &Stage, w: File) -> FleaError {
    let e = torn_error(p, dst);
    let e = discard_copy(p, dst, stage, w.metadata(), e);
    drop(w);
    e
}

fn record_open(p: &mut Progress, named: &Path, seen: std::io::Result<Metadata>) {
    if let Some(writer) = p.manifest.as_mut() {
        match seen {
            Ok(meta) => writer.record(named, &meta),
            Err(_) => writer.overflow(),
        }
    }
}
