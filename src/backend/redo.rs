// Redo repeats journaled operations against their recorded inputs and never replaces a destination.
use super::opsreq::OpMsg;
use super::undo::list::{self, List};
use super::undo::{self, Entry, ItemIdentity, Step};
use crate::error::{from_io, FleaError};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

#[path = "redoapply.rs"]
mod redoapply;
use redoapply::apply;
#[path = "redolink.rs"]
mod redolink;
#[path = "redopreflight.rs"]
pub(super) mod preflight;
use preflight::{Preflight, RunState};
pub(crate) use redolink::{reopen, undone_in};

struct ReplayStep {
    step: Step,
    input: Option<ItemIdentity>,
    parent: Option<(PathBuf, ItemIdentity)>,
    // The folder a link was undone in, as its undo held it. The parent's name may itself be a link to it.
    folder: Option<ItemIdentity>,
}

// What one replay did: the steps that landed, the identities they moved, how it ended, and what a landed step left behind.
pub(crate) struct Ran {
    pub entry: Entry,
    pub changes: Vec<(ItemIdentity, ItemIdentity)>,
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
pub(crate) type SavedStep = (Step, Option<ItemIdentity>, Option<(PathBuf, ItemIdentity)>, Option<ItemIdentity>);
pub(crate) type SavedSteps = Vec<SavedStep>;

// For each link an undo took back, newest first: the folder it was in, or why its redo is refused.
pub(crate) type Folders = Vec<Result<ItemIdentity, FleaError>>;

fn error(path: &Path, message: &str) -> FleaError {
    FleaError { where_: "redo".into(), path: path.to_string_lossy().into(), msg: message.into() }
}

// Sample output: "1 item was left in place: a: no", or "2 items were left in place: a: no; b: no".
pub(crate) fn left_in_place(skipped: &[String]) -> String {
    match skipped {
        [only] => format!("1 item was left in place: {only}"),
        many => format!("{} items were left in place: {}", many.len(), many.join("; ")),
    }
}

fn source(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { from, .. } | Step::Copied { from, .. } | Step::Tags { path: from, .. } => Some(from),
        Step::Linked { source, .. } => Some(source),
        Step::Trashed(entry) => Some(&entry.original),
        _ => None,
    }
}

fn destination(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { to, .. } | Step::Copied { to, .. } => Some(to),
        Step::Linked { path, .. } => Some(path),
        Step::MadeDir { path, .. } | Step::MadeFile { path, .. } | Step::RemovedEmptyDir { path, .. } => Some(path),
        _ => None,
    }
}

const CHANGED: &str = "the original item changed or was replaced; redo left it in place";
const EXISTS: &str = "an item with that name is already there, so redo left it in place";

// linux/magic.h's exFAT magic: that driver moves a folder's birth time when a redone step writes into it.
const EXFAT_SUPER_MAGIC: i64 = 0x2011BAB0;

// The folder a step lands in is still the one it was; on exFAT dev, inode and kind decide, since its birth time moves.
fn same_folder(recorded: &ItemIdentity, current: &ItemIdentity, magic: impl FnOnce() -> Option<i64>) -> bool {
    recorded.same_item(current) || (recorded.parts() == current.parts() && magic() == Some(EXFAT_SUPER_MAGIC))
}

impl Replay {
    // The lists of copied files a redo still reads its steps from.
    pub(crate) fn lists(&self) -> impl Iterator<Item = u64> + '_ {
        self.steps.iter().filter_map(|saved| list::nonce_of(&saved.step))
    }

    // None when nothing is left to do again: an item a failed link or redo left in the Trash is only ever brought back.
    pub fn capture(mut entry: Entry, folders: Folders) -> Option<Result<Self, FleaError>> {
        entry.steps.retain(|step| !matches!(step, Step::Trashed(trashed) if trashed.folder.is_some()));
        (!entry.steps.is_empty()).then(|| Self::captured(entry, folders))
    }
    fn captured(entry: Entry, mut folders: Folders) -> Result<Self, FleaError> {
        let mut steps = Vec::new();
        let mut produced: HashSet<PathBuf> = HashSet::new();
        let mounts = super::iomount::mountinfo().unwrap_or_default();
        for step in entry.steps {
            // A convert's step names the file it read, and a copy of that file is not the conversion.
            // Redo makes a MadeFile empty, and a pasted image's bytes left with the clipboard.
            if matches!(step, Step::Created { .. } | Step::Barrier) || matches!(entry.op.as_str(), "convert" | undo::PASTE_OP) {
                return Err(error(Path::new(""), "this operation cannot be redone"));
            }
            let listed = list::is_list(&step);
            let staged_source = matches!(&step, Step::Moved { from, .. } if produced.contains(from));
            let input = match &step {
                // A list's files carry their own sources, and it names the folder they go back into.
                _ if listed || staged_source => None,
                Step::Copied { source, .. } => Some(source.clone()),
                _ => source(&step).map(|path| ItemIdentity::inspect_in(path, &mounts)).transpose()?,
            };
            let parent = destination(&step).map(|path| {
                let parent = if listed { Some(path) } else { path.parent() }.filter(|p| p.is_absolute())
                    .ok_or_else(|| error(path, "the destination has no absolute parent"))?;
                Ok::<_, FleaError>((parent.to_path_buf(), ItemIdentity::inspect_in(parent, &mounts)?))
            }).transpose()?;
            // An undo goes from the newest step to the oldest, so the oldest link's folder is the last one.
            let folder = match &step {
                Step::Linked { path, .. } => Some(folders.pop().unwrap_or_else(|| Err(error(path, redolink::UNPROVEN)))?),
                _ => None,
            };
            if let Step::Moved { from, to, .. } = &step {
                produced.remove(from);
                produced.insert(to.clone());
            }
            steps.push(ReplayStep { step, input, parent, folder });
        }
        // A partial bulk rename that stopped with files under staging names must never replay into hidden names.
        if entry.op == "bulkrename" && produced.iter().any(|path| preflight::is_bulk_temp(path)) {
            return Err(error(Path::new(""), "this operation cannot be redone"));
        }
        Ok(Self { op: entry.op, steps })
    }
    pub fn op(&self) -> &str { &self.op }
    pub fn len(&self) -> usize {
        self.steps.iter().map(|saved| if list::is_list(&saved.step) { List::open(&saved.step).map_or(1, |files| files.count) } else { 1 }).sum()
    }
    pub(crate) fn steps(&self) -> impl Iterator<Item = &Step> { self.steps.iter().map(|saved| &saved.step) }
    // Every field the file needs to rebuild this replay for a redo in another window.
    pub(crate) fn steps_data(&self) -> (String, SavedSteps) {
        (self.op.clone(), self.steps.iter().map(|saved| (saved.step.clone(), saved.input.clone(), saved.parent.clone(), saved.folder.clone())).collect())
    }
    pub(crate) fn from_steps(op: String, steps: SavedSteps) -> Self {
        Self { op, steps: steps.into_iter().map(|(step, input, parent, folder)| ReplayStep { step, input, parent, folder }).collect() }
    }
    pub fn rebase(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        self.rebase_with(
            &mut |identity| if identity.unchanged_for_move(old) { *identity = new.clone(); },
            &mut |identity| if identity.same_item(old) { *identity = new.clone(); },
        );
    }
    // `moved` rewrites an input or a step's identity; `item` rewrites the parent folder's, which is judged looser.
    pub(crate) fn rebase_with(&mut self, moved: &mut impl FnMut(&mut ItemIdentity), item: &mut impl FnMut(&mut ItemIdentity)) {
        for saved in &mut self.steps {
            if let Some(identity) = &mut saved.input { moved(identity); }
            if let Some((_, identity)) = &mut saved.parent { item(identity); }
            if let Some(identity) = &mut saved.folder { item(identity); }
            super::undorebase::rebase_step(&mut saved.step, moved);
        }
    }
    fn check_folder(saved: &ReplayStep, mounts: &str) -> Result<(), FleaError> {
        if let Some((path, identity)) = &saved.parent
            && !same_folder(identity, &ItemIdentity::inspect_in(path, mounts)?, || super::fsinfo::magic_of(path)) {
                return Err(error(path, redolink::REPLACED));
            }
        Ok(())
    }
    // Each file of a list as the step it stands for, once the folder they go into is judged.
    fn each(saved: &ReplayStep, mounts: &str, cancel: &AtomicBool, mut one: impl FnMut(ReplayStep) -> Result<(), FleaError>) -> Result<(), FleaError> {
        Self::check_folder(saved, mounts)?;
        let redo = |e| FleaError { where_: "redo".into(), ..e };
        let mut files = List::open(&saved.step).map_err(redo)?;
        while let Some(step) = files.next().map_err(redo)? {
            if cancel.load(Ordering::Relaxed) { return Err(error(Path::new(""), "redo cancelled")); }
            let input = if let Step::Copied { source, .. } = &step { Some(source.clone()) } else { None };
            one(ReplayStep { step, input, parent: None, folder: None })?;
        }
        Ok(())
    }
    #[cfg(test)]
    fn check(saved: &ReplayStep, vacated: bool) -> Result<(), FleaError> {
        let mounts = super::iomount::mountinfo().unwrap_or_default();
        Self::check_in(saved, saved.input.as_ref(), None, vacated, &mounts).map(drop)
    }
    fn check_in(saved: &ReplayStep, expected: Option<&ItemIdentity>, mut preflight: Option<&mut Preflight>, vacated: bool, mounts: &str) -> Result<bool, FleaError> {
        let staged_source = preflight.as_ref().is_some_and(|state| {
            matches!(&saved.step, Step::Moved { from, .. } if saved.input.is_none() && state.produced.contains(from))
        });
        if let Some(path) = source(&saved.step) {
            if staged_source {
                if !path.is_absolute() { return Err(error(path, CHANGED)); }
            } else if let Some(identity) = expected {
                // A tag write moves the file's ctime, so a tag step is judged by the item alone and its replay compares the tags.
                let judge: fn(&ItemIdentity, &ItemIdentity) -> bool = if matches!(saved.step, Step::Tags { .. }) { ItemIdentity::same_item } else { ItemIdentity::unchanged_for_move };
                let same = |now: &ItemIdentity| judge(identity, now) || identity.renumbered(now, mounts);
                if !path.is_absolute() || !same(&ItemIdentity::inspect_in(path, mounts)?) {
                    return Err(error(path, CHANGED));
                }
            } else if matches!(saved.step, Step::Moved { .. }) {
                return Err(error(path, CHANGED));
            }
        }
        Self::check_folder(saved, mounts)?;
        super::mergeapply::check_emptied(&saved.step)?;
        let mut same_slot = false;
        if let Some(path) = destination(&saved.step).filter(|_| !vacated && !matches!(saved.step, Step::RemovedEmptyDir { .. })) {
            if let Some(state) = preflight.as_deref_mut() {
                if state.produced.contains(path) { return Err(error(path, EXISTS)); }
                if state.take_vacated(path) { return Ok(false); }
            }
            match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(from_io("redo", &path.to_string_lossy(), &e)),
                Ok(meta) if preflight.is_some_and(|state| state.take_alias(path, &meta)) => {}
                // A case-only rename on a case-insensitive drive finds its own source under the new name, which move_any takes through a temp name.
                Ok(_) if matches!(saved.step, Step::Moved { .. }) && !staged_source && source(&saved.step).is_some_and(|from| super::renamecompat::is_same_item_for_move(from, path)) => {
                    same_slot = true;
                }
                Ok(_) => return Err(error(path, EXISTS)),
            }
        }
        Ok(same_slot)
    }
    pub fn run(mut self, id: usize, cancel: &AtomicBool, tx: &Sender<OpMsg>) -> Ran {
        let mut state = RunState::default();
        let mounts = super::iomount::mountinfo().unwrap_or_default();
        let folders = self.renumber_folders(&mounts, cancel);
        let staged_paths: HashSet<PathBuf> = self.steps.iter().filter_map(|saved| match &saved.step {
            Step::Moved { from, .. } if saved.input.is_none() => Some(from.clone()),
            _ => None,
        }).collect();
        let result = (|| {
            folders?;
            // Earlier Trashed or Moved steps can free a name or stage a source for a later step of the same entry.
            let mut preflight = Preflight::default();
            for (index, saved) in self.steps.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) { return Err(error(Path::new(""), "redo cancelled")); }
                if list::is_list(&saved.step) {
                    let track = index + 1 < self.steps.len();
                    Self::each(saved, &mounts, cancel, |file| {
                        Self::check_in(&file, file.input.as_ref(), Some(&mut preflight), false, &mounts)?;
                        if track && let Step::Copied { to, .. } = &file.step { preflight.produced.insert(to.clone()); }
                        Ok(())
                    })?;
                    continue;
                }
                let same_slot = Self::check_in(saved, saved.input.as_ref(), Some(&mut preflight), false, &mounts)?;
                // Asked before the first step, since a replace trashes the original before its link is made.
                redolink::check(saved, &mounts)?;
                match &saved.step {
                    Step::Trashed(entry) => preflight.vacate(&entry.original, saved.input.as_ref()),
                    Step::Moved { from, to, .. } => {
                        if same_slot { preflight.produced.remove(from); } else { preflight.vacate(from, saved.input.as_ref()); }
                        preflight.produced.insert(to.clone());
                    }
                    Step::Copied { to, .. } | Step::Linked { path: to, .. } | Step::MadeDir { path: to, .. } | Step::MadeFile { path: to, .. } => {
                        preflight.produced.insert(to.clone());
                    }
                    _ => {}
                }
            }
            let mut skipped: Vec<String> = Vec::new();
            // Files a list added to the count, so each file reports under its own place.
            let mut more = 0;
            for (index, saved) in self.steps.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) { return Err(error(Path::new(""), "redo cancelled")); }
                if let (true, Step::Copied { from, to, rename_fat, .. }) = (list::is_list(&saved.step), &saved.step) {
                    let history = from.parent().and_then(Path::parent).map(Path::to_path_buf);
                    let start = state.steps.len();
                    let mut run = list::Run::new(history, to, start);
                    let landed = Self::each(saved, &mounts, cancel, |file| {
                        let expected = file.input.as_ref().map(|id| state.chain.resolve(id));
                        Self::check_in(&file, expected.as_ref(), None, false, &mounts)?;
                        let landed = land((&file, None), expected.as_ref(), (id, index + more), cancel, tx, &mut state);
                        run.gather(&mut state.steps);
                        more += 1;
                        landed
                    });
                    run.finish(&mut state.steps);
                    if *rename_fat {
                        state.steps.get_mut(start..).into_iter().flatten().for_each(super::fatnames::mark_step);
                    }
                    landed?;
                    more = more.saturating_sub(1);
                    continue;
                }
                // The item a link replaced goes to the Trash on the link's own turn, from the folder the link holds open.
                if redolink::replaces(self.steps.get(index + 1), saved) { continue; }
                let original = index.checked_sub(1).map(|at| &self.steps[at]).filter(|original| redolink::replaces(Some(saved), original));
                if let Some(original) = original {
                    let orig_expected = original.input.as_ref().map(|id| state.chain.resolve(id));
                    Self::check_in(original, orig_expected.as_ref(), None, false, &mounts)?;
                }
                let staged = match &saved.step {
                    Step::Moved { from, .. } if saved.input.is_none() => state.live.get(from),
                    _ => None,
                };
                let expected = saved.input.as_ref().or(staged).map(|id| state.chain.resolve(id));
                Self::check_in(saved, expected.as_ref(), None, original.is_some(), &mounts)?;
                match land((saved, original), expected.as_ref(), (id, index + more), cancel, tx, &mut state) {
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
        list::moved(state.changes.iter().map(|(old, new)| (old, new)));
        // What a landed step left behind is said beside any failure, and by itself it is none: the redo is done.
        let result = result.map_err(|mut e| {
            e.where_ = "redo".into();
            state.notes.insert(0, std::mem::take(&mut e.msg));
            e.msg = std::mem::take(&mut state.notes).join("; ");
            e
        });
        Ran { entry: Entry { op: self.op, steps: state.steps }, changes: state.changes, result, left: state.notes.join("; "), records: state.records }
    }
}

// One step done again, with the identities it gave its item for the rest of the history.
fn land(
    pair: (&ReplayStep, Option<&ReplayStep>), expected: Option<&ItemIdentity>, (id, index): (usize, usize),
    cancel: &AtomicBool, tx: &Sender<OpMsg>, state: &mut RunState,
) -> Result<(), FleaError> {
    let (saved, before) = (pair.0, state.steps.len());
    let outcome = apply(pair, id, index, cancel, tx, state);
    if let Some(step) = state.steps.get(before..).and_then(<[Step]>::last) {
        match (&saved.step, step) {
            (Step::Copied { created: old, .. }, Step::Copied { created: new, .. }) => state.changes.push((old.clone(), new.clone())),
            (Step::MadeFile { identity: old, .. }, Step::MadeFile { identity: new, .. }) => state.changes.push((old.clone(), new.clone())),
            (Step::MadeDir { identity: old, .. }, Step::MadeDir { identity: new, .. }) => state.changes.push((old.clone(), new.clone())),
            (Step::Linked { identity: old, .. }, Step::Linked { identity: new, .. }) => state.changes.push((old.clone(), new.clone())),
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
