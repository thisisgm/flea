// Replay capture, source/destination validation, and list iteration helpers for redo.rs.
use super::preflight::{self, Preflight};
use super::redolink;
use super::{error, io_error, Folders, Replay, ReplayStep};
use crate::backend::undo::list::{self, List};
use crate::backend::undo::{self, Entry, ItemIdentity, Step};
use crate::error::FleaError;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const CHANGED: &str = "the original item changed or was replaced; redo left it in place";
pub(super) const EXISTS: &str = "an item with that name is already there, so redo left it in place";
// linux/magic.h's exFAT magic: that driver moves a folder's birth time when a redone step writes into it.
pub(super) const EXFAT_SUPER_MAGIC: i64 = 0x2011BAB0;

// Sample output: "1 item was left in place: a: no", or "2 items were left in place: a: no; b: no".
pub(crate) fn left_in_place(skipped: &[String]) -> String {
    match skipped {
        [only] => format!("1 item was left in place: {only}"),
        many => format!(
            "{} items were left in place: {}",
            many.len(),
            many.join("; ")
        ),
    }
}

pub(super) fn source(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { from, .. } | Step::Copied { from, .. } | Step::Tags { path: from, .. } => {
            Some(from)
        }
        Step::Linked { source, .. } => Some(source),
        Step::Trashed(entry) => Some(&entry.original),
        _ => None,
    }
}

pub(super) fn destination(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { to, .. } | Step::Copied { to, .. } => Some(to),
        Step::Linked { path, .. } => Some(path),
        Step::MadeDir { path, .. }
        | Step::MadeFile { path, .. }
        | Step::RemovedEmptyDir { path, .. } => Some(path),
        _ => None,
    }
}

// The folder a step lands in is still the one it was; on exFAT dev, inode and kind decide, since its birth time moves.
pub(super) fn same_folder(
    recorded: &ItemIdentity,
    current: &ItemIdentity,
    magic: impl FnOnce() -> Option<i64>,
) -> bool {
    recorded.same_item(current)
        || (recorded.parts() == current.parts() && magic() == Some(EXFAT_SUPER_MAGIC))
}

impl Replay {
    // The lists of copied files a redo still reads its steps from.
    pub(crate) fn lists(&self) -> impl Iterator<Item = u64> + '_ {
        self.steps
            .iter()
            .filter_map(|saved| list::nonce_of(&saved.step))
    }

    // None when nothing is left to do again: an item a failed link or redo left in the Trash is only ever brought back.
    pub fn capture(mut entry: Entry, folders: Folders) -> Option<Result<Self, FleaError>> {
        entry
            .steps
            .retain(|step| !matches!(step, Step::Trashed(trashed) if trashed.folder.is_some()));
        (!entry.steps.is_empty()).then(|| Self::captured(entry, folders))
    }

    pub fn op(&self) -> &str {
        &self.op
    }

    pub fn len(&self) -> usize {
        self.steps
            .iter()
            .map(|saved| {
                if list::is_list(&saved.step) {
                    List::open(&saved.step).map_or(1, |files| files.count)
                } else {
                    1
                }
            })
            .sum()
    }

    pub(super) fn captured(entry: Entry, mut folders: Folders) -> Result<Self, FleaError> {
        let mut steps = Vec::new();
        let mut produced: HashSet<PathBuf> = HashSet::new();
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        for step in entry.steps {
            // A convert's step names the file it read, and a copy of that file is not the conversion.
            // Redo makes a MadeFile empty, and a pasted image's bytes left with the clipboard.
            if matches!(step, Step::Created { .. } | Step::Barrier)
                || matches!(entry.op.as_str(), "convert" | undo::PASTE_OP)
            {
                return Err(error(Path::new(""), "this operation cannot be redone"));
            }
            let listed = list::is_list(&step);
            let staged_source =
                matches!(&step, Step::Moved { from, .. } if produced.contains(from));
            let input = match &step {
                // A list's files carry their own sources, and it names the folder they go back into.
                _ if listed || staged_source => None,
                Step::Copied { source, .. } => Some(source.clone()),
                _ => source(&step)
                    .map(|path| ItemIdentity::inspect_in(path, &mounts))
                    .transpose()?,
            };
            let parent = destination(&step)
                .map(|path| {
                    let parent = if listed { Some(path) } else { path.parent() }
                        .filter(|p| p.is_absolute())
                        .ok_or_else(|| error(path, "the destination has no absolute parent"))?;
                    Ok::<_, FleaError>((
                        parent.to_path_buf(),
                        ItemIdentity::inspect_in(parent, &mounts)?,
                    ))
                })
                .transpose()?;
            // An undo goes from the newest step to the oldest, so the oldest link's folder is the last one.
            let folder = match &step {
                Step::Linked { path, .. } => Some(
                    folders
                        .pop()
                        .unwrap_or_else(|| Err(error(path, redolink::UNPROVEN)))?,
                ),
                _ => None,
            };
            if let Step::Moved { from, to, .. } = &step {
                produced.remove(from);
                produced.insert(to.clone());
            }
            steps.push(ReplayStep {
                step,
                input,
                parent,
                folder,
            });
        }
        // A partial bulk rename that stopped with files under staging names must never replay into hidden names.
        if entry.op == "bulkrename" && produced.iter().any(|path| preflight::is_bulk_temp(path)) {
            return Err(error(Path::new(""), "this operation cannot be redone"));
        }
        Ok(Self {
            op: entry.op,
            steps,
        })
    }

    pub(super) fn check_folder(saved: &ReplayStep, mounts: &str) -> Result<(), FleaError> {
        if let Some((path, identity)) = &saved.parent
            && !same_folder(identity, &ItemIdentity::inspect_in(path, mounts)?, || {
                crate::backend::fsinfo::magic_of(path)
            })
        {
            return Err(error(path, redolink::REPLACED));
        }
        Ok(())
    }

    // Each file of a list as the step it stands for, once the folder they go into is judged.
    pub(super) fn each(
        saved: &ReplayStep,
        mounts: &str,
        cancel: &AtomicBool,
        mut one: impl FnMut(ReplayStep) -> Result<(), FleaError>,
    ) -> Result<(), FleaError> {
        Self::check_folder(saved, mounts)?;
        let redo = |e| FleaError {
            where_: "redo".into(),
            ..e
        };
        let mut files = List::open(&saved.step).map_err(redo)?;
        while let Some(step) = files.next().map_err(redo)? {
            if cancel.load(Ordering::Relaxed) {
                return Err(error(Path::new(""), "redo cancelled"));
            }
            let input = if let Step::Copied { source, .. } = &step {
                Some(source.clone())
            } else {
                None
            };
            one(ReplayStep {
                step,
                input,
                parent: None,
                folder: None,
            })?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn check(saved: &ReplayStep, vacated: bool) -> Result<(), FleaError> {
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        Self::check_in(saved, saved.input.as_ref(), None, vacated, &mounts).map(drop)
    }

    pub(super) fn check_in(
        saved: &ReplayStep,
        expected: Option<&ItemIdentity>,
        mut preflight: Option<&mut Preflight>,
        vacated: bool,
        mounts: &str,
    ) -> Result<bool, FleaError> {
        let staged_source = preflight.as_ref().is_some_and(|state| {
            matches!(&saved.step, Step::Moved { from, .. } if saved.input.is_none() && state.produced.contains(from))
        });
        if let Some(path) = source(&saved.step) {
            if staged_source {
                if !path.is_absolute() {
                    return Err(error(path, CHANGED));
                }
            } else if let Some(identity) = expected {
                // A tag write moves the file's ctime, so a tag step is judged by the item alone and its replay compares the tags.
                let judge: fn(&ItemIdentity, &ItemIdentity) -> bool =
                    if matches!(saved.step, Step::Tags { .. }) {
                        ItemIdentity::same_item
                    } else {
                        ItemIdentity::unchanged_for_move
                    };
                let same =
                    |now: &ItemIdentity| judge(identity, now) || identity.renumbered(now, mounts);
                if !path.is_absolute() || !same(&ItemIdentity::inspect_in(path, mounts)?) {
                    return Err(error(path, CHANGED));
                }
            } else if matches!(saved.step, Step::Moved { .. }) {
                return Err(error(path, CHANGED));
            }
        }
        Self::check_folder(saved, mounts)?;
        crate::backend::mergeapply::check_emptied(&saved.step)?;
        let mut same_slot = false;
        if let Some(path) = destination(&saved.step)
            .filter(|_| !vacated && !matches!(saved.step, Step::RemovedEmptyDir { .. }))
        {
            if let Some(state) = preflight.as_deref_mut() {
                if state.produced.contains(path) {
                    return Err(error(path, EXISTS));
                }
                if state.take_vacated(path) {
                    return Ok(false);
                }
            }
            match path.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error(path, &e)),
                Ok(meta) if preflight.is_some_and(|state| state.take_alias(path, &meta)) => {}
                // A case-only rename on a case-insensitive drive finds its own source under the new name, which move_any takes through a temp name.
                Ok(_)
                    if matches!(saved.step, Step::Moved { .. })
                        && !staged_source
                        && source(&saved.step).is_some_and(|from| {
                            crate::backend::renamecompat::is_same_item_for_move(from, path)
                        }) =>
                {
                    same_slot = true;
                }
                Ok(_) => return Err(error(path, EXISTS)),
            }
        }
        Ok(same_slot)
    }
}
