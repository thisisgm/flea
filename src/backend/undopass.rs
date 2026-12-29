// One undo or redo of the newest entry, over the session's own journal or the shared one.
use super::list::ListHold;
use super::pair::Freed;
use super::reversal::{reverse_in, Reversed};
use super::{err, is_barrier, Entry, ItemIdentity, Journal, Reached, Step, UndoToken};
use crate::backend::movebatch::undo_batch::UndoBatch;
use crate::backend::redo::Ran;
use crate::error::FleaError;

#[path = "undoagain.rs"]
mod again;
pub(crate) use again::UndoFailure;
#[path = "undo_staged.rs"]
mod staged;

pub(crate) struct ClaimedUndo {
    pub(crate) entry: Entry,
    shared: Option<(crate::backend::undoshare::Shared, crate::backend::undoshare::ClaimOrder)>,
    // Held from claim to reversal finish so sweep_lists never deletes a list in transit.
    _lists: Option<ListHold>,
}

// Reverses one undo step, routing consecutive cross-device regular-file moves through UndoBatch.
fn reverse_one(
    step: &Step,
    op: &str,
    mounts: &str,
    freed: &mut Freed,
    batch: &mut UndoBatch,
    on_moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Result<Option<Result<ItemIdentity, FleaError>>, FleaError> {
    match step {
        Step::Moved { from, to, after, .. } => {
            freed.name.take();
            batch.move_step(from, to, after, mounts, on_moved)?;
            Ok(None)
        }
        Step::RemovedEmptyDir { path, mode } => {
            freed.name.take();
            if path.symlink_metadata().is_ok() {
                batch.flush(mounts, on_moved)?;
            }
            if let Err(e) = crate::backend::mergeapply::recreate_emptied(path, *mode) {
                let _ = batch.flush(mounts, on_moved);
                return Err(e);
            }
            batch.touch_dir(path.parent());
            Ok(None)
        }
        _ => {
            batch.flush(mounts, on_moved)?;
            match reverse_in(step, op, mounts, freed)? {
                Reversed::Moved(old, new) => {
                    on_moved(old, new);
                    Ok(None)
                }
                Reversed::Unlinked(folder) => Ok(Some(folder)),
                Reversed::Done => Ok(None),
            }
        }
    }
}

struct PassOut {
    changes: Vec<(ItemIdentity, ItemIdentity)>,
    folders: Vec<Result<ItemIdentity, FleaError>>,
    skipped: Vec<String>,
    restored: Vec<Step>,
    // The steps that are reversed, by their place in the entry; None when that is not certain.
    landed: Option<Vec<usize>>,
    // Where the item the pass stopped at must return, when the link in its place went before.
    folder: Option<ItemIdentity>,
    returned: Option<ItemIdentity>,
    retry_safe: bool,
    result: Result<(), FleaError>,
}

// Reverses every step in reverse order, always flushing the batch, closing home syncs, and updating undo lists.
fn run_undo_pass(
    journal: &mut Journal,
    entry: &Entry,
    mounts: &str,
    skip_mode_tags: bool,
) -> PassOut {
    let mut out = PassOut {
        changes: Vec::new(),
        folders: Vec::new(),
        skipped: Vec::new(),
        restored: Vec::new(),
        landed: (entry.op != "bulkrename").then(Vec::new),
        folder: None,
        returned: None,
        retry_safe: true,
        result: Ok(()),
    };
    // Declared before the syncs, so a folder it holds is still open when they run.
    let mut freed = Freed::default();
    let mut batch = UndoBatch::new();
    let syncs = crate::backend::homerestore::SyncBatch::open();
    let mut on_moved = |old: ItemIdentity, new: ItemIdentity| {
        journal.rebase(&old, &new);
        out.changes.push((old, new));
    };
    let mut done = 0;
    let looked = staged::look_first(entry, mounts);
    let ready = looked.is_ok();
    out.result = (|| -> Result<(), FleaError> {
        looked?;
        if let Some(done) = crate::backend::topdirtrash::try_restore_remote_batch(&entry.steps) {
            // Its workers do not say which items are back.
            out.landed = None;
            return done;
        }
        for (at, step) in entry.steps.iter().enumerate().rev() {
            batch.at = at;
            if skip_mode_tags && matches!(step, Step::Mode { .. } | Step::Tags { .. }) {
                batch.flush(mounts, &mut on_moved)?;
                if let Err(e) = reverse_in(step, &entry.op, mounts, &mut freed) {
                    out.skipped.push(format!("{}: {}", e.path, e.msg));
                } else {
                    out.restored.push(step.clone());
                    batch.landed.push(at);
                }
                done += 1;
                continue;
            }
            if let Some(folder) = reverse_one(step, &entry.op, mounts, &mut freed, &mut batch, &mut on_moved)? {
                out.folders.push(folder);
            }
            // A move says so itself, because one between two drives lands with its batch.
            if !matches!(step, Step::Moved { .. }) {
                batch.landed.push(at);
            }
            done += 1;
        }
        batch.flush(mounts, &mut on_moved)
    })()
    // Nothing moved when the look failed, so nothing can be hidden.
    .map_err(|error| if ready { staged::name_hidden(entry, done, error) } else { error });
    out.landed = out.landed.map(|_| batch.landed);
    out.retry_safe = batch.retry_safe;
    out.folder = freed.left.take();
    out.returned = freed.returned.take();
    syncs.close();
    super::list::moved(out.changes.iter().map(|(old, new)| (old, new)));
    out
}

impl Journal {
    // A failing step stops the rest, mode and tag steps skip changed paths with a note, and shared entries reattach this backend's manifests.
    #[cfg(test)]
    pub fn undo(&mut self) -> Result<String, FleaError> {
        self.undo_matching(None)
    }

    #[cfg(test)]
    pub(super) fn undo_matching(&mut self, token: Option<&UndoToken>) -> Result<String, FleaError> {
        self.undo_with_progress(token).map_err(|failure| failure.error)
    }

    #[cfg(test)]
    pub(crate) fn undo_with_progress(&mut self, token: Option<&UndoToken>) -> Result<String, UndoFailure> {
        let claimed = self.claim_undo_entry(token)?;
        self.reverse_claimed(claimed)
    }

    // Claims the exact entry undo will reverse so the worker's scope guard matches it before spawning.
    pub(crate) fn claim_undo_entry(
        &mut self,
        token: Option<&UndoToken>,
    ) -> Result<ClaimedUndo, FleaError> {
        self.last_touched = Reached::default();
        self.retry_pending();
        if let Some(restored) = super::leafclaim::recovery::recover()? {
            return Err(FleaError {
                where_: "undo".into(),
                path: restored.to_string_lossy().into_owned(),
                msg: "restored an item from an interrupted copy undo".into(),
            });
        }
        let lists = self.hold_lists();
        if self.has_pending() {
            return Err(err("the undo history is busy; try again"));
        }
        if token.is_some_and(|key| {
            key.revision != self.revision || key.generation.is_some() != self.shared.is_some()
        }) {
            return Err(err("That job can no longer be undone."));
        }
        self.recorded = None;
        if let Some(shared) = self.shared.clone() {
            let (mut entry, order) =
                match crate::backend::undoshare::claim_undo_matching(&shared, token) {
                    Ok(Some(pair)) => pair,
                    Ok(None) => {
                        return Err(err(if token.is_some() {
                            "That job can no longer be undone."
                        } else {
                            "there is nothing to undo"
                        }))
                    }
                    Err(()) if shared.contended() => {
                        return Err(err("the undo history is busy; try again"))
                    }
                    Err(()) => {
                        self.shared = None;
                        return Err(FleaError {
                            where_: "undo".into(),
                            path: String::new(),
                            msg: "the undo history could not be read".into(),
                        });
                    }
                };
            self.revision = self.revision.wrapping_add(1);
            // The claim already spent the barrier, so this answers and never replays it.
            if is_barrier(&entry) {
                self.prune();
                return Err(FleaError {
                    where_: "undo".into(),
                    path: String::new(),
                    msg: "That operation was too large to undo.".into(),
                });
            }
            for step in &mut entry.steps {
                if let Step::Copied {
                    manifest,
                    manifest_nonce: Some(nonce),
                    ..
                } = step
                    && let Some(handle) = self.manifests.remove(nonce)
                {
                    *manifest = Some(handle);
                }
            }
            return Ok(ClaimedUndo {
                entry,
                shared: Some((shared, order)),
                _lists: lists,
            });
        }
        if token.is_some_and(|key| self.entries.last() != Some(&key.entry)) {
            return Err(err("That job can no longer be undone."));
        }
        let entry = match self.entries.pop() {
            Some(e) => e,
            None => return Err(err("there is nothing to undo")),
        };
        self.revision = self.revision.wrapping_add(1);
        Ok(ClaimedUndo {
            entry,
            shared: None,
            _lists: lists,
        })
    }

    pub(crate) fn reverse_claimed(&mut self, claimed: ClaimedUndo) -> Result<String, UndoFailure> {
        // One mount table serves the whole pass, so a thousand steps never read it a thousand times.
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        let ClaimedUndo {
            mut entry,
            shared,
            _lists,
        } = claimed;
        let tried = again::take_mark(&mut entry);
        self.last_touched = Reached::of(&entry.steps);
        if let Some((shared, order)) = shared {
            let op = entry.op.clone();
            let mut pass = run_undo_pass(self, &entry, &mounts, false);
            if let Err(error) = std::mem::replace(&mut pass.result, Ok(())) {
                let error = self.refused(&entry, tried, pass, Some((&shared, order)), &mounts, error);
                self.prune();
                return Err(error);
            }
            // Half an operation is never offered to Redo.
            let undone = (!tried).then_some((entry, pass.folders));
            let _ = crate::backend::undoshare::finish_undone(&shared, undone, &pass.changes, order.generation);
            self.prune();
            return Ok(op);
        }
        let mut pass = run_undo_pass(self, &entry, &mounts, true);
        if let Err(error) = std::mem::replace(&mut pass.result, Ok(())) {
            return Err(self.refused(&entry, tried, pass, None, &mounts, error));
        }
        let PassOut { folders, skipped, mut restored, .. } = pass;
        if !skipped.is_empty() {
            // The undone half stays redoable, so redo replays it before anything older.
            if !restored.is_empty() {
                restored.reverse();
                let partial = Entry {
                    op: entry.op.clone(),
                    steps: restored.clone(),
                };
                self.redo
                    .extend(crate::backend::redo::Replay::capture(partial, folders));
            }
            return Err(FleaError {
                where_: "undo".into(),
                path: String::new(),
                msg: match restored.len() {
                    0 => crate::backend::redo::left_in_place(&skipped),
                    1 => format!(
                        "{}; 1 item was restored for redo",
                        crate::backend::redo::left_in_place(&skipped)
                    ),
                    n => format!(
                        "{}; {n} items were restored for redo",
                        crate::backend::redo::left_in_place(&skipped)
                    ),
                },
            }.into());
        }
        let op = entry.op.clone();
        if !tried {
            self.redo
                .extend(crate::backend::redo::Replay::capture(entry, folders));
        }
        Ok(op)
    }

    pub fn redo_info(&mut self) -> Result<(String, usize), FleaError> {
        self.retry_pending();
        if self.has_pending() {
            return Err(err("the undo history is busy; try again"));
        }
        if let Some(shared) = self.shared.clone() {
            let info = crate::backend::undoshare::redo_info(&shared);
            self.prune();
            return info;
        }
        match self.redo.last() {
            Some(Ok(replay)) => Ok((replay.op().to_string(), replay.len())),
            Some(Err(error)) => Err(FleaError {
                where_: "redo".into(),
                path: error.path.clone(),
                msg: error.msg.clone(),
            }),
            None => Err(FleaError {
                where_: "redo".into(),
                path: String::new(),
                msg: "there is nothing to redo".into(),
            }),
        }
    }

    pub fn redo(
        &mut self,
        id: usize,
        cancel: &std::sync::atomic::AtomicBool,
        tx: &std::sync::mpsc::Sender<crate::backend::opsreq::OpMsg>,
    ) -> Result<String, FleaError> {
        self.retry_pending();
        if self.has_pending() {
            return Err(err("the undo history is busy; try again"));
        }
        self.revision = self.revision.wrapping_add(1);
        self.recorded = None;
        self.last_touched = Reached::default();
        let lists = self.hold_lists();
        if self.shared.is_some() {
            let (result, touched) =
                crate::backend::undoshare::redo_newest(&mut self.shared, id, cancel, tx);
            self.last_touched = touched;
            super::list::unpark(&self.last_touched.lists);
            self.prune();
            drop(lists);
            self.sweep_lists();
            return result;
        }
        let replay = self.redo.pop().ok_or_else(|| FleaError {
            where_: "redo".into(),
            path: String::new(),
            msg: "there is nothing to redo".into(),
        })??;
        let Ran {
            entry,
            changes,
            result,
            left,
        } = replay.run(id, cancel, tx);
        for (old, new) in changes {
            self.rebase(&old, &new);
        }
        self.last_touched = Reached {
            left,
            ..Reached::of(&entry.steps)
        };
        if !entry.steps.is_empty() {
            self.entries.push(entry);
        }
        if result.is_err() {
            self.redo.clear();
        }
        result
    }
}

#[cfg(test)]
#[path = "undoagain_tests.rs"]
mod again_tests;
