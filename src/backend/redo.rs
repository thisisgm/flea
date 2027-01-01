// Redo repeats journaled operations against their recorded inputs and never replaces a destination.
use super::opsreq::OpMsg;
#[cfg(test)]
use super::undo;
use super::undo::list;
use super::undo::{Entry, ItemIdentity, Step};
use crate::error::{from_io, FleaError};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

#[path = "redoapply.rs"]
mod redoapply;
use redoapply::{apply, record_landed};
#[path = "redocheck.rs"]
mod redocheck;
pub(crate) use redocheck::left_in_place;
#[cfg(test)]
use redocheck::EXFAT_SUPER_MAGIC;
use redocheck::{destination, same_folder, CHANGED};

pub(super) fn error(path: &Path, message: &str) -> FleaError {
    FleaError {
        where_: "redo".into(),
        path: path.to_string_lossy().into(),
        msg: message.into(),
    }
}

pub(super) fn io_error(path: &Path, e: &std::io::Error) -> FleaError {
    from_io("redo", &path.to_string_lossy(), e)
}
#[path = "redopreflight.rs"]
pub(super) mod preflight;
#[path = "redolink.rs"]
mod redolink;
use preflight::{Preflight, RunState};
pub(crate) use redolink::{reopen, undone_in};

struct ReplayStep {
    step: Step,
    input: Option<ItemIdentity>,
    parent: Option<(PathBuf, ItemIdentity)>,
    // The folder a link was undone in, as its undo held it. The parent's name may itself be a link to it.
    folder: Option<ItemIdentity>,
}

// What one replay did: the steps that landed, the identities they moved or recreated, how it ended, and what a landed step left behind.
pub(crate) struct Ran {
    pub entry: Entry,
    pub changes: Vec<(ItemIdentity, ItemIdentity)>,
    pub recreated: Vec<(super::undorebase::CompactPath, ItemIdentity, ItemIdentity)>,
    pub hardlinks: Vec<(ItemIdentity, ItemIdentity)>,
    pub result: Result<String, FleaError>,
    pub left: String,
    // Where the redone folders' records are, until the history keeps them.
    pub records: super::copymanifest::Batch,
}

pub(crate) struct Replay {
    op: String,
    steps: Vec<ReplayStep>,
}

// One alias for the wire form steps_data and from_steps share, so neither signature repeats it.
pub(crate) type SavedStep = (
    Step,
    Option<ItemIdentity>,
    Option<(PathBuf, ItemIdentity)>,
    Option<ItemIdentity>,
);
pub(crate) type SavedSteps = Vec<SavedStep>;

// For each link an undo took back, newest first: the folder it was in, or why its redo is refused.
pub(crate) type Folders = Vec<Result<ItemIdentity, FleaError>>;

impl Replay {
    pub(crate) fn steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().map(|saved| &saved.step)
    }

    // Every field the file needs to rebuild this replay for a redo in another window.
    pub(crate) fn steps_data(&self) -> (String, SavedSteps) {
        (
            self.op.clone(),
            self.steps
                .iter()
                .map(|saved| {
                    (
                        saved.step.clone(),
                        saved.input.clone(),
                        saved.parent.clone(),
                        saved.folder.clone(),
                    )
                })
                .collect(),
        )
    }

    pub(crate) fn from_steps(op: String, steps: SavedSteps) -> Self {
        Self {
            op,
            steps: steps
                .into_iter()
                .map(|(step, input, parent, folder)| ReplayStep {
                    step,
                    input,
                    parent,
                    folder,
                })
                .collect(),
        }
    }

    pub fn rebase(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        let mut moved = |identity: &mut ItemIdentity| {
            if identity.unchanged_for_move(old) {
                *identity = new.clone();
            }
        };
        for saved in &mut self.steps {
            if let Some(identity) = &mut saved.input {
                moved(identity);
            }
            if let Some((_, identity)) = &mut saved.parent
                && identity.same_item(old)
            {
                *identity = new.clone();
            }
            if let Some(identity) = &mut saved.folder
                && identity.same_item(old)
            {
                *identity = new.clone();
            }
            super::undorebase::rebase_step(&mut saved.step, &mut moved);
        }
    }

    pub(crate) fn rebase_redo(&mut self, map: &mut super::undorebase::RebaseMap) -> Result<(), ()> {
        for saved in &mut self.steps {
            super::undorebase::rebase_replay_step(
                &mut saved.step,
                saved.input.as_mut(),
                saved.parent.as_mut(),
                saved.folder.as_mut(),
                map,
            )?;
        }
        Ok(())
    }

    pub fn run(mut self, id: usize, cancel: &AtomicBool, tx: &Sender<OpMsg>) -> Ran {
        let mut state = RunState::default();
        let mounts = super::iomount::mountinfo().unwrap_or_default();
        let folders = self.renumber_folders(&mounts, cancel);
        let staged_paths: HashSet<PathBuf> = self
            .steps
            .iter()
            .filter_map(|saved| match &saved.step {
                Step::Moved { from, .. } if saved.input.is_none() => Some(from.clone()),
                _ => None,
            })
            .collect();
        let result = (|| {
            folders?;
            // Earlier Trashed or Moved steps can free a name or stage a source for a later step of the same entry.
            let mut preflight = Preflight::default();
            for (index, saved) in self.steps.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(error(Path::new(""), "redo cancelled"));
                }
                if list::is_list(&saved.step) {
                    let track = index + 1 < self.steps.len();
                    Self::each(saved, &mounts, cancel, |file| {
                        Self::check_in(
                            &file,
                            file.input.as_ref(),
                            Some(&mut preflight),
                            false,
                            &mounts,
                        )?;
                        if track && let Step::Copied { to, .. } = &file.step {
                            preflight.produced.insert(to.clone());
                        }
                        Ok(())
                    })?;
                    continue;
                }
                let same_slot = Self::check_in(
                    saved,
                    saved.input.as_ref(),
                    Some(&mut preflight),
                    false,
                    &mounts,
                )?;
                // Asked before the first step, since a replace trashes the original before its link is made.
                redolink::check(saved, &mounts)?;
                match &saved.step {
                    Step::Trashed(entry) => preflight.vacate(&entry.original, saved.input.as_ref()),
                    Step::Moved { from, to, .. } => {
                        if same_slot {
                            preflight.produced.remove(from);
                        } else {
                            preflight.vacate(from, saved.input.as_ref());
                        }
                        preflight.produced.insert(to.clone());
                    }
                    Step::Copied { to, .. }
                    | Step::Linked { path: to, .. }
                    | Step::MadeDir { path: to, .. }
                    | Step::MadeFile { path: to, .. } => {
                        preflight.produced.insert(to.clone());
                    }
                    _ => {}
                }
            }
            let mut skipped: Vec<String> = Vec::new();
            // Files a list added to the count, so each file reports under its own place.
            let mut more = 0;
            for (index, saved) in self.steps.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(error(Path::new(""), "redo cancelled"));
                }
                if let (
                    true,
                    Step::Copied {
                        from,
                        to,
                        rename_fat,
                        ..
                    },
                ) = (list::is_list(&saved.step), &saved.step)
                {
                    let history = from.parent().and_then(Path::parent).map(Path::to_path_buf);
                    let start = state.steps.len();
                    let mut run = list::Run::new(history, to, start);
                    let landed = Self::each(saved, &mounts, cancel, |file| {
                        let expected = file.input.as_ref().map(|id| state.chain.resolve(id));
                        Self::check_in(&file, expected.as_ref(), None, false, &mounts)?;
                        let landed = land(
                            (&file, None),
                            expected.as_ref(),
                            (id, index + more),
                            cancel,
                            tx,
                            &mut state,
                        );
                        run.gather(&mut state.steps);
                        more += 1;
                        landed
                    });
                    run.finish(&mut state.steps);
                    if *rename_fat {
                        state
                            .steps
                            .get_mut(start..)
                            .into_iter()
                            .flatten()
                            .for_each(super::fatnames::mark_step);
                    }
                    landed?;
                    more = more.saturating_sub(1);
                    continue;
                }
                // The item a link replaced goes to the Trash on the link's own turn, from the folder the link holds open.
                if redolink::replaces(self.steps.get(index + 1), saved) {
                    continue;
                }
                let original = index
                    .checked_sub(1)
                    .map(|at| &self.steps[at])
                    .filter(|original| redolink::replaces(Some(saved), original));
                if let Some(original) = original {
                    let orig_expected = original.input.as_ref().map(|id| state.chain.resolve(id));
                    Self::check_in(original, orig_expected.as_ref(), None, false, &mounts)?;
                }
                let staged = match &saved.step {
                    Step::Moved { from, .. } if saved.input.is_none() => state.live.get(from),
                    _ => None,
                };
                let expected = saved
                    .input
                    .as_ref()
                    .or(staged)
                    .map(|id| state.chain.resolve(id));
                Self::check_in(saved, expected.as_ref(), None, original.is_some(), &mounts)?;
                match land(
                    (saved, original),
                    expected.as_ref(),
                    (id, index + more),
                    cancel,
                    tx,
                    &mut state,
                ) {
                    Ok(()) => {}
                    Err(e) if matches!(saved.step, Step::Mode { .. } | Step::Tags { .. }) => {
                        skipped.push(format!("{}: {}", e.path, e.msg));
                        continue;
                    }
                    Err(e) => return Err(e),
                }
                #[cfg(test)]
                preflight::run_after_step(index, cancel);
            }
            if !skipped.is_empty() {
                return Err(error(Path::new(""), &left_in_place(&skipped)));
            }
            Ok(self.op.clone())
        })();
        if result.is_err() {
            preflight::rollback_staged(&mut state, &staged_paths, &mounts);
        }
        // What a landed step left behind is said beside any failure, and by itself it is none: the redo is done.
        let result = result.map_err(|mut e| {
            e.where_ = "redo".into();
            state.notes.insert(0, std::mem::take(&mut e.msg));
            e.msg = std::mem::take(&mut state.notes).join("; ");
            e
        });
        Ran {
            entry: Entry {
                op: self.op,
                steps: state.steps,
            },
            changes: state.changes,
            recreated: state.recreated,
            hardlinks: state.hardlinks,
            result,
            left: state.notes.join("; "),
            records: state.records,
        }
    }
}

// One step done again, with the identities it gave its item for the rest of the history.
fn land(
    pair: (&ReplayStep, Option<&ReplayStep>),
    expected: Option<&ItemIdentity>,
    (id, index): (usize, usize),
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    state: &mut RunState,
) -> Result<(), FleaError> {
    let (saved, before) = (pair.0, state.steps.len());
    let outcome = apply(pair, id, index, cancel, tx, state);
    if state.steps.len() > before {
        record_landed(&saved.step, expected, state);
    }
    outcome
}

#[cfg(test)]
#[path = "redo_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "redo_birth_tests.rs"]
mod birth_tests;

#[cfg(test)]
#[path = "redo_case_tests.rs"]
mod case_tests;

#[cfg(test)]
#[path = "redo_swap_tests.rs"]
mod swap_tests;

#[cfg(test)]
#[path = "redo_hardlink_cancel_tests.rs"]
mod hardlink_cancel_tests;

#[cfg(test)]
#[path = "redo_landed_tests.rs"]
mod landed_tests;

#[cfg(test)]
#[path = "redo_sshfs_tests.rs"]
mod sshfs_tests;
