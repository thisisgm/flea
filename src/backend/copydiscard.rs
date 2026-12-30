// How a copied file that did not finish goes: only the file this copy wrote, never another item that has its name by now.
use super::{At, FleaError, Progress, Stage};
use crate::backend::copyfile::{cancelled, proof::Proof};
use crate::backend::copyfile::{landed, left_partial, remember_landed, root::set_aside};
use crate::backend::undo::leafclaim::Refused;
use crate::backend::unheld;
use std::fs::{File, Metadata};

// A hidden sibling goes as a cancel's does; an in-place file or a sibling that would not go stays for the journal.
pub(super) fn left_half_written(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    seen: std::io::Result<Metadata>,
    proof: Option<Proof>,
    e: FleaError,
) -> FleaError {
    let seen = seen.as_ref().ok();
    if stage.staged() {
        return discard_copy(p, dst, stage, seen, proof, e);
    }
    record_partial(p, dst, stage, seen, proof, e)
}

// The metadata comes from the open file or from the verified return to its old name.
pub(in crate::backend::copyfile) fn discard_copy(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    seen: Option<&Metadata>,
    proof: Option<Proof>,
    mut e: FleaError,
) -> FleaError {
    match stage.discard(seen) {
        Ok(()) => e,
        Err(Refused::Replaced) => leave_theirs(p, dst, stage, e),
        Err(error) => {
            super::super::cleanup_error(&mut e, &error);
            match error {
                Refused::Kept(..) => super::super::kept_cleanup(p, error, e),
                Refused::Returned(_, meta) => record_partial(p, dst, stage, Some(&meta), proof, e),
                _ if stage.private_folder() => leave_theirs(p, dst, stage, e),
                _ if stage.still_written(seen) => record_partial(p, dst, stage, seen, proof, e),
                _ => leave_theirs(p, dst, stage, e),
            }
        }
    }
}

// The name holds an item this copy did not write, so nothing here or in the journal names it for removal.
fn leave_theirs(p: &mut Progress, dst: At, stage: &Stage, mut e: FleaError) -> FleaError {
    if stage.needs_named_proof() {
        return retain_stage(p, dst, stage, e);
    }
    p.note_unverified_remnant();
    if stage.private_folder() {
        e.where_ = unheld::RETAINED.into();
        if let Some(path) = stage.retained_folder() {
            return left_partial(p, &path, e);
        }
    } else if stage.sibling_leaf().is_some() {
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
    seen: Option<&Metadata>,
    proof: Option<Proof>,
    e: FleaError,
) -> FleaError {
    if stage.private_folder() {
        return leave_theirs(p, dst, stage, e);
    }
    let named = match stage.sibling_leaf() {
        Some(leaf) => dst.named.with_file_name(leaf),
        None => dst.named.to_path_buf(),
    };
    if let Some(meta) = seen {
        remember_landed(p, meta);
    }
    if let Some(writer) = p.manifest.as_mut() {
        match seen {
            Some(meta) => writer.record_proved(&named, meta, proof.filter(|_| stage.own_times())),
            None => writer.overflow(),
        }
    }
    left_partial(p, &named, e)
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

pub(super) fn retain_stage(p: &mut Progress, dst: At, stage: &Stage, e: FleaError) -> FleaError {
    let path = if stage.private_folder() {
        stage.reported_folder()
    } else {
        let named = stage.sibling_leaf().map_or_else(|| dst.named.to_path_buf(), |leaf| dst.named.with_file_name(leaf));
        Some(landed::reported_path(At { at: stage.at(), named: &named }))
    };
    retain_unverified(p, path, e)
}

// The open inode may have been edited in place. Its metadata alone cannot authorize cleanup.
pub(super) fn unfinished(
    p: &mut Progress,
    dst: At,
    stage: &Stage,
    w: &File,
    proof: Option<&Proof>,
    e: FleaError,
    discard: bool,
) -> FleaError {
    if stage.is_unnamed() {
        return e;
    }
    let seen = if let Some(proof) = proof {
        let discarding_cancelled_copy = discard && !p.for_move && cancelled(p);
        match proof.verify_stream(w, stage.at(), p.cancel, discarding_cancelled_copy) {
            Ok(meta) if discarding_cancelled_copy || !cancelled(p) => Ok(meta),
            _ => return retain_stage(p, dst, stage, e),
        }
    } else {
        w.metadata()
    };
    if discard {
        discard_copy(p, dst, stage, seen.as_ref().ok(), proof.copied(), e)
    } else {
        left_half_written(p, dst, stage, seen, proof.copied(), e)
    }
}

pub(in crate::backend::copyfile) fn retain_unverified(p: &mut Progress<'_>, path: Option<std::path::PathBuf>, mut e: FleaError) -> FleaError {
    p.note_unverified_remnant();
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = None;
    }
    e.where_ = unheld::RETAINED.to_string();
    if let Some(path) = path {
        if crate::backend::collide::cancelled(&e.msg) {
            let leftover = crate::backend::collide::MTP_LEFTOVER;
            e.msg.push_str(&format!("{leftover}{:?}.", flea::bytename::path_text(&path)));
        } else {
            e.msg.push_str(&format!("; left at {:?}", flea::bytename::path_text(&path)));
        }
        return left_partial(p, &path, e);
    }
    e
}
