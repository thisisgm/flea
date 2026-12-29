// Executes one validated redo step and records what it wrote onto the step list.
use super::super::copyfile::{copy_any, move_any, Progress};
use super::super::opsreq::{transferitem::partial_step, OpMsg, PROGRESS_EVERY};
use super::super::undo::{self, ItemIdentity, Step};
use super::{error, redolink, ReplayStep};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::time::Instant;

// `original` is the step whose item a link replaces, which only a link has.
pub(super) fn apply(
    (saved, original): (&ReplayStep, Option<&ReplayStep>),
    id: usize,
    index: usize,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    steps: &mut Vec<Step>,
    notes: &mut Vec<String>,
) -> Result<(), FleaError> {
    match &saved.step {
        Step::Copied { from, to, .. } | Step::Moved { from, to, .. } => {
            let identity = ItemIdentity::inspect(from)?;
            let name = from.file_name().unwrap_or_default().exact_text().to_string();
            let mut last = Instant::now() - PROGRESS_EVERY;
            let mut sink = |bytes, total| {
                if last.elapsed() >= PROGRESS_EVERY {
                    last = Instant::now();
                    // corner: a redo runs no sweep of its own, so its card counts bytes without a total, which is
                    // the same state a batch shows while it is still counting.
                    let _ = tx.send(OpMsg::Progress { id, index, name: name.clone(), bytes, total, scanned: 0 });
                }
            };
            let mut durability = super::super::durable::Durability::begin(to.parent().unwrap_or(to));
            durability.rename_fat = matches!(saved.step, Step::Copied { rename_fat: true, .. } | Step::Moved { rename_fat: true, .. });
            let moving = matches!(saved.step, Step::Moved { .. });
            let mut progress = Progress { cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: None, durability: Some(&mut durability), for_move: moving, copied_entries: 0 };
            let mut result = if moving { move_any(from, to, &mut progress) } else { copy_any(from, to, &mut progress) };
            // Judged by the copy as it was published, since another program can have changed it by now.
            let partial = result.as_mut().err().and_then(|err| partial_step(from, identity.clone(), &mut progress, err));
            drop(progress);
            if result.is_ok() {
                // The bytes landed; only the folder confirmation can still fail, so the step stays journalled either way.
                #[cfg(test)]
                super::preflight::run_after_rename(index);
                let step = if moving { moved(from, to, identity) } else { undo::copied(from, to, identity) };
                let flushed = durability.flush_dirs();
                let mut step = step?;
                if durability.rename_fat { super::super::fatnames::mark_step(&mut step); }
                steps.push(step);
                if flushed.is_err() {
                    return Err(error(to, super::super::durable::DIR_UNCONFIRMED));
                }
            } else if let Some(mut step) = partial {
                if durability.rename_fat { super::super::fatnames::mark_step(&mut step); }
                steps.push(step);
            }
            result
        }
        Step::MadeDir { path, .. } => {
            std::fs::create_dir(path).map_err(|e| from_io("redo", &path.exact_text(), &e))?;
            steps.push(Step::MadeDir { path: path.clone(), identity: ItemIdentity::inspect(path)? });
            Ok(())
        }
        Step::RemovedEmptyDir { path, mode } => super::super::mergeapply::redo_emptied(path, *mode, steps),
        Step::MadeFile { path, .. } => {
            let parent = path.parent().ok_or_else(|| error(path, "the new file has no parent"))?;
            let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| error(path, "the filename cannot be represented"))?;
            let (path, identity) = super::super::menu_actions::create_file(parent, name).map_err(|e| error(path, &e))?;
            steps.push(Step::MadeFile { path, identity });
            Ok(())
        }
        Step::Trashed(entry) => {
            let (mut trashed, failed, _) = super::super::trash::trash(std::slice::from_ref(&entry.original));
            if failed != 0 || trashed.len() != 1 { return Err(error(&entry.original, "could not move the original item back to Trash")); }
            steps.push(Step::Trashed(trashed.remove(0)));
            Ok(())
        }
        Step::Tags { path, before, after, dev, ino, born, generation } => super::super::tagsundo::replay(path, before, after, (*dev, *ino), (*born, *generation), &saved.step, steps),
        Step::Created { path } => Err(error(path, "this operation cannot be redone")),
        // A barrier never reaches a replay; refusing here keeps it from running as a file.
        Step::Barrier => Err(error(Path::new(""), "That operation was too large to undo.")),
        Step::Linked { path, source, kind, .. } => redolink::replay((saved, original), (path, source, kind), steps, notes),
        Step::Mode { path, before, after, dev, ino, born, generation } => {
            super::super::permissions::chmod_pinned(path, *dev, *ino, (*born, *generation), *before, *after)
                .map_err(|msg| error(path, &msg))?;
            steps.push(saved.step.clone());
            Ok(())
        }
    }
}

// A same-folder move can land with a new inode (sshfs hard-link or copy fallback), so read the destination
// directly without iomount's 5s limit and fall back to before only on a real I/O error.
// A move across folders can cross drives (new dev and ino), so a failed read returns its error instead.
fn moved(from: &Path, to: &Path, before: ItemIdentity) -> Result<Step, FleaError> {
    if from.parent().is_some_and(|parent| to.parent() == Some(parent)) {
        let after = inspect_after(to).unwrap_or_else(|| before.clone());
        Ok(Step::Moved { from: from.to_path_buf(), to: to.to_path_buf(), before, after, rename_fat: false })
    } else {
        undo::moved(from, to, before)
    }
}

// Matches bulkrename::inspect_after: direct symlink_metadata with no timeout.
fn inspect_after(path: &Path) -> Option<ItemIdentity> {
    #[cfg(test)]
    if super::preflight::take_fail_after_read() {
        return None;
    }
    path.symlink_metadata().ok().map(|meta| ItemIdentity::record(&meta))
}
