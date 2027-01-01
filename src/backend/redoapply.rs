// Executes one validated redo step and records what it wrote onto the step list.
use super::super::copyfile::{copy_any, move_any, Progress};
use super::super::copymanifest::{self, Tree};
use super::super::iomount;
use super::super::opsreq::{
    transferitem::{partial_step, unproven},
    OpMsg, PROGRESS_EVERY,
};
use super::super::undo::{self, ItemIdentity, Step};
use super::{error, redolink, ReplayStep, RunState};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;

// `original` is the step whose item a link replaces, which only a link has.
pub(super) fn apply(
    (saved, original): (&ReplayStep, Option<&ReplayStep>),
    id: usize,
    index: usize,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    RunState {
        steps,
        notes,
        records,
        guessed,
        ..
    }: &mut RunState,
) -> Result<(), FleaError> {
    *guessed = false;
    match &saved.step {
        Step::Copied { from, to, .. } | Step::Moved { from, to, .. } => {
            let identity = ItemIdentity::inspect(from)?;
            let name = from
                .file_name()
                .unwrap_or_default()
                .exact_text()
                .to_string();
            let mut last = Instant::now() - PROGRESS_EVERY;
            let mut sink = |bytes, total| {
                if last.elapsed() >= PROGRESS_EVERY {
                    last = Instant::now();
                    // corner: a redo runs no sweep of its own, so its card counts bytes without a total, which is
                    // the same state a batch shows while it is still counting.
                    let _ = tx.send(OpMsg::Progress {
                        id,
                        index,
                        name: name.clone(),
                        bytes,
                        total,
                        scanned: 0,
                    });
                }
            };
            let mut durability =
                super::super::durable::Durability::begin(to.parent().unwrap_or(to));
            durability.rename_fat = matches!(
                saved.step,
                Step::Copied {
                    rename_fat: true,
                    ..
                } | Step::Moved {
                    rename_fat: true,
                    ..
                }
            );
            let moving = matches!(saved.step, Step::Moved { .. });
            let manifest = identity
                .is_dir()
                .then(|| records.writer(from, to))
                .flatten();
            let mut progress = Progress {
                cancel,
                on_bytes: &mut sink,
                partial: None,
                tree: None,
                manifest,
                durability: Some(&mut durability),
                for_move: moving,
                copied_entries: 0,
            };
            let mut result = if moving {
                move_any(from, to, &mut progress)
            } else {
                copy_any(from, to, &mut progress)
            };
            // A file put in the copy within one clock tick shows only in its records. A cancelled copy can be half removed,
            // and Undo then goes by the records alone.
            // So does a hidden copy whose own cleanup stopped, since no other program was given its name.
            if let (Err(err), Some(at)) = (&mut result, progress.partial.clone())
                && at == *to
                && !cancel.load(Ordering::Relaxed)
                && let Some(made) = progress.manifest.as_mut()
                && made.usable()
            {
                let why = match made.holds_only(&at, cancel) {
                    Tree::Untouched => None,
                    Tree::Changed(_) => Some("the destination changed"),
                    Tree::Unreadable => Some("the copy could not be checked"),
                };
                if let Some(why) = why {
                    progress.partial = None;
                    err.msg = super::super::ops::unjournaled_partial(&err.msg, &at, why);
                }
            }
            // Judged by the copy as it was published, since another program can have changed it by now.
            let partial = result
                .as_mut()
                .err()
                .and_then(|err| partial_step(from, identity.clone(), &mut progress, err));
            let landed = progress.durability.as_mut().and_then(|d| d.landed.take());
            let (manifest, entries) = (progress.manifest.take(), progress.copied_entries);
            drop(progress);
            if result.is_ok() {
                // The bytes landed; only the folder confirmation can still fail, so the step stays journalled either way.
                #[cfg(test)]
                super::preflight::run_after_rename(index);
                // The item as it landed, since another one can have its name by now. A plain rename remembers none.
                let step = match (moving, landed) {
                    (true, Some(after)) => Ok(undo::moved_with_identity(from, to, identity, after)),
                    (true, None) => moved(&saved.step, from, to, identity).map(|(step, sure)| {
                        *guessed = !sure;
                        step
                    }),
                    (false, Some(created)) => Ok(undo::copied_as(from, to, identity, created)),
                    (false, None) => Err(unproven(to)),
                };
                let flushed = durability.flush_dirs();
                let mut step = step?;
                if let Step::Copied { manifest: made, .. } = &mut step {
                    *made = copymanifest::finish_complete(manifest, to, entries);
                }
                if durability.rename_fat {
                    super::super::fatnames::mark_step(&mut step);
                }
                steps.push(step);
                if flushed.is_err() {
                    return Err(error(to, super::super::durable::DIR_UNCONFIRMED));
                }
            } else if let Some(mut step) = partial {
                if durability.rename_fat {
                    super::super::fatnames::mark_step(&mut step);
                }
                steps.push(step);
            }
            result
        }
        Step::MadeDir { path, .. } => {
            std::fs::create_dir(path).map_err(|e| from_io("redo", &path.exact_text(), &e))?;
            steps.push(Step::MadeDir {
                path: path.clone(),
                identity: ItemIdentity::inspect(path)?,
            });
            Ok(())
        }
        Step::RemovedEmptyDir { path, mode } => {
            super::super::mergeapply::redo_emptied(path, *mode, steps)
        }
        Step::MadeFile { path, .. } => {
            let parent = path
                .parent()
                .ok_or_else(|| error(path, "the new file has no parent"))?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| error(path, "the filename cannot be represented"))?;
            let (path, identity) = super::super::menu_actions::create_file(parent, name)
                .map_err(|e| error(path, &e))?;
            steps.push(Step::MadeFile { path, identity });
            Ok(())
        }
        Step::Trashed(entry) => {
            let (mut trashed, failed, _) =
                super::super::trash::trash(std::slice::from_ref(&entry.original));
            if failed != 0 || trashed.len() != 1 {
                return Err(error(
                    &entry.original,
                    "could not move the original item back to Trash",
                ));
            }
            steps.push(Step::Trashed(trashed.remove(0)));
            Ok(())
        }
        Step::Tags {
            path,
            before,
            after,
            dev,
            ino,
            born,
            generation,
        } => super::super::tagsundo::replay(
            path,
            before,
            after,
            (*dev, *ino),
            (*born, *generation),
            &saved.step,
            steps,
        ),
        Step::Created { path } => Err(error(path, "this operation cannot be redone")),
        // A barrier never reaches a replay; refusing here keeps it from running as a file.
        Step::Barrier => Err(error(
            Path::new(""),
            "That operation was too large to undo.",
        )),
        Step::Linked {
            path, source, kind, ..
        } => redolink::replay((saved, original), (path, source, kind), steps, notes),
        Step::Mode {
            path,
            before,
            after,
            dev,
            ino,
            born,
            generation,
        } => {
            super::super::permissions::chmod_pinned(
                path,
                *dev,
                *ino,
                (*born, *generation),
                *before,
                *after,
            )
            .map_err(|msg| error(path, &msg))?;
            steps.push(saved.step.clone());
            Ok(())
        }
    }
}

// A same-folder move can land with a new inode (sshfs hard-link or copy fallback), so read the destination
// directly without iomount's 5s limit and fall back to before only on a real I/O error.
// A move across folders returns the error of a failed read instead.
// Another program can have the name by now. Its item is not the renamed one, so the step keeps what was renamed, and neither Undo
// nor an older entry takes the other item for it. sshfs numbers the renamed item anew, and Undo finds it by its date and length.
// A FUSE drive may number items by their names, so the number is the one of the first move, but another item there has it too.
// The step then holds what was read, and the answer is false: it is no proof for an older step.
fn moved(
    saved: &Step,
    from: &Path,
    to: &Path,
    before: ItemIdentity,
) -> Result<(Step, bool), FleaError> {
    let now = if from
        .parent()
        .is_some_and(|parent| to.parent() == Some(parent))
    {
        inspect_after(to)
    } else {
        Some(ItemIdentity::inspect(to)?)
    };
    let (after, sure) = match now {
        Some(now) if before.unedited(&now) => (now, true),
        Some(now)
            if matches!(saved, Step::Moved { after, .. } if after.unedited(&now))
                && now.on_fuse(&iomount::mount_body()) =>
        {
            (now, false)
        }
        _ => (before.clone(), true),
    };
    Ok((undo::moved_with_identity(from, to, before, after), sure))
}

// Records moved and recreated identity transitions for the last landed redo step.
pub(super) fn record_landed(saved: &Step, expected: Option<&ItemIdentity>, state: &mut RunState) {
    let Some(landed) = state.steps.last() else {
        return;
    };
    match (saved, landed) {
        (
            Step::Copied { created: old, .. },
            Step::Copied {
                to, created: new, ..
            },
        ) => {
            state
                .recreated
                .push((state.recreated_dirs.intern(to), old.clone(), new.clone()));
        }
        (
            Step::MadeFile { identity: old, .. },
            Step::MadeFile {
                path,
                identity: new,
            },
        ) => {
            state
                .recreated
                .push((state.recreated_dirs.intern(path), old.clone(), new.clone()));
        }
        (
            Step::MadeDir { identity: old, .. },
            Step::MadeDir {
                path,
                identity: new,
            },
        ) => {
            state
                .recreated
                .push((state.recreated_dirs.intern(path), old.clone(), new.clone()));
        }
        (
            Step::Linked { identity: old, .. },
            Step::Linked {
                path,
                source,
                identity: new,
                kind,
            },
        ) => {
            state
                .recreated
                .push((state.recreated_dirs.intern(path), old.clone(), new.clone()));
            // A hard link shares the existing source inode and updates its ctime at the link, source, and any live sibling link.
            if *kind == super::super::link::LinkKind::Hard {
                let src = state.recreated_dirs.intern(source);
                if *old != *new && old.unedited(new) {
                    state
                        .recreated
                        .push((src.clone(), old.clone(), new.clone()));
                    state.hardlinks.push((old.clone(), new.clone()));
                }
                if let Some(exp) = expected
                    && *exp != *old
                    && *exp != *new
                    && exp.unedited(new)
                {
                    state.recreated.push((src, exp.clone(), new.clone()));
                    state.hardlinks.push((exp.clone(), new.clone()));
                }
            }
        }
        (Step::Moved { from, to, .. }, Step::Moved { before, after, .. }) => {
            let old = expected.unwrap_or(before);
            state.live.remove(from);
            state.live.insert(to.clone(), after.clone());
            // A match without the number may be another item, and an older copy step would take this one as its own to delete.
            if old.unchanged_for_move(before) && !state.guessed {
                state.chain.record(old, after);
                state.changes.push((old.clone(), after.clone()));
            }
        }
        _ => {}
    }
}

// Matches bulkrename::inspect_after: direct symlink_metadata with no timeout.
fn inspect_after(path: &Path) -> Option<ItemIdentity> {
    #[cfg(test)]
    if super::preflight::take_fail_after_read() {
        return None;
    }
    path.symlink_metadata()
        .ok()
        .map(|meta| ItemIdentity::record(&meta))
}
