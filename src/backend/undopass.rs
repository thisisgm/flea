// One undo or redo of the newest entry, over the session's own journal or the shared one.
use super::pair::Freed;
use super::reversal::{reverse_in, Reversed};
use super::{err, is_barrier, Entry, Journal, Reached, Step, UndoToken};
use crate::backend::redo::Ran;
use crate::error::FleaError;

impl Journal {
    // A failing step stops the rest, mode and tag steps skip changed paths with a note, and shared entries reattach this backend's manifests.
    pub fn undo(&mut self) -> Result<String, FleaError> {
        self.undo_matching(None)
    }

    pub(super) fn undo_matching(&mut self, token: Option<&UndoToken>) -> Result<String, FleaError> {
        // One mount table serves the whole pass, so a thousand steps never read it a thousand times.
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        self.last_touched = Reached::default();
        self.retry_pending();
        let _lists = self.hold_lists();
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
            let (mut entry, r#gen) =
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
            let op = entry.op.clone();
            self.last_touched = Reached::of(&entry.steps);
            let (mut changes, mut folders) = (Vec::new(), Vec::new());
            // Declared before the syncs, so a folder it holds is still open when they run.
            let mut freed = Freed::default();
            // Every home restore below syncs its folders once at close, before the journal records the undo.
            let syncs = crate::backend::homerestore::SyncBatch::open();
            for step in entry.steps.iter().rev() {
                match reverse_in(step, &entry.op, &mounts, &mut freed) {
                    Ok(Reversed::Moved(old, new)) => {
                        self.rebase(&old, &new);
                        changes.push((old, new));
                    }
                    Ok(Reversed::Unlinked(folder)) => folders.push(folder),
                    Ok(Reversed::Done) => {}
                    Err(error) => {
                        syncs.close();
                        super::list::moved(changes.iter().map(|(old, new)| (old, new)));
                        let _ = crate::backend::undoshare::finish_undone(
                            &shared, None, &changes, r#gen,
                        );
                        self.prune();
                        return Err(error);
                    }
                }
            }
            syncs.close();
            super::list::moved(changes.iter().map(|(old, new)| (old, new)));
            let undone = Some((entry, folders));
            let _ = crate::backend::undoshare::finish_undone(&shared, undone, &changes, r#gen);
            self.prune();
            return Ok(op);
        }
        if token.is_some_and(|key| self.entries.last() != Some(&key.entry)) {
            return Err(err("That job can no longer be undone."));
        }
        let entry = match self.entries.pop() {
            Some(e) => e,
            None => return Err(err("there is nothing to undo")),
        };
        self.revision = self.revision.wrapping_add(1);
        self.last_touched = Reached::of(&entry.steps);
        let mut skipped: Vec<String> = Vec::new();
        let mut changes = Vec::new();
        let mut restored: Vec<Step> = Vec::new();
        let mut folders = Vec::new();
        let mut freed = Freed::default();
        let syncs = crate::backend::homerestore::SyncBatch::open();
        for step in entry.steps.iter().rev() {
            if matches!(step, Step::Mode { .. } | Step::Tags { .. }) {
                if let Err(e) = reverse_in(step, &entry.op, &mounts, &mut freed) {
                    skipped.push(format!("{}: {}", e.path, e.msg));
                } else {
                    restored.push(step.clone());
                }
                continue;
            }
            let reversed = reverse_in(step, &entry.op, &mounts, &mut freed);
            match reversed.inspect_err(|_| super::list::moved(changes.iter().map(|(old, new)| (old, new))))? {
                Reversed::Moved(old, new) => {
                    self.rebase(&old, &new);
                    changes.push((old, new));
                }
                Reversed::Unlinked(folder) => folders.push(folder),
                Reversed::Done => {}
            }
        }
        super::list::moved(changes.iter().map(|(old, new)| (old, new)));
        syncs.close();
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
            });
        }
        let op = entry.op.clone();
        self.redo
            .extend(crate::backend::redo::Replay::capture(entry, folders));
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
