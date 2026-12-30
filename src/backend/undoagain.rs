// What a refused Undo leaves for the next one: the steps still to do, as one entry on top of the history.
use super::{Entry, ItemIdentity, Journal, ListHold, PassOut, Step};
use crate::backend::renamecompat::{KEPT, STRANDED};
use crate::backend::undocodec::MAX_STEPS;
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare::{self, ClaimOrder, Shared};
use crate::error::FleaError;
use flea::protocol::UndoProgress;
use std::collections::HashSet;

#[derive(Debug)]
pub(crate) struct UndoFailure {
    pub(crate) error: FleaError,
    pub(crate) progress: UndoProgress,
}

impl From<FleaError> for UndoFailure {
    fn from(error: FleaError) -> Self {
        Self { error, progress: UndoProgress::default() }
    }
}

// A barrier before other steps marks what a refused Undo left. An older Flea reverses the rest and then stops at it.
pub(super) fn take_mark(entry: &mut Entry) -> bool {
    let marked = matches!(entry.steps[..], [Step::Barrier, _, ..]);
    if marked {
        entry.steps.remove(0);
    }
    marked
}

// Whether the step that was refused can still work later. A copy or a new file that changed or went since never can, and a
// folder that was copied may be half removed, so only one that is out of reach, with its drive or folder away, is tried again.
fn may_work(step: &Step, mounts: &str) -> bool {
    let (path, made, whole) = match step {
        Step::Created { .. } => return false,
        Step::Copied { to, created, manifest, merge, .. } => (to, created, !created.is_dir() && manifest.is_none() && !merge),
        Step::MadeFile { path, identity } | Step::Linked { path, identity, .. } => (path, identity, true),
        _ => return true,
    };
    // A refused sshfs probe can leave a second name, and another try could create one more.
    if made.on_sshfs(mounts) {
        return false;
    }
    // A plain look checks whether the original step could still be used.
    let (path, made) = (path.clone(), made.clone());
    crate::backend::iomount::call_nofollow(&path.clone(), mounts, "journal", move || match path.symlink_metadata() {
        Ok(now) => whole && made.unchanged_for_move(&ItemIdentity::record(&now)),
        // Gone from a folder that is there, it is not ours to look for.
        Err(e) => e.kind() != std::io::ErrorKind::NotFound || !path.parent().is_some_and(std::path::Path::is_dir),
    })
    .unwrap_or(true)
}

// None when nothing is left to do, when it is not certain what is left, or when this was the second try and reversed nothing.
// Transient storage errors keep the retry while its remaining records still identify what to reverse.
fn left(entry: &Entry, tried: bool, pass: &mut PassOut, mounts: &str) -> Option<Entry> {
    let landed: HashSet<usize> = pass.landed.as_ref()?.iter().copied().collect();
    if tried && landed.is_empty() && !pass.unsaved {
        return None;
    }
    let mut steps = vec![Step::Barrier];
    let open = entry.steps.iter().enumerate().filter(|(at, _)| !landed.contains(at));
    steps.extend(open.map(|(_, step)| step.clone()));
    if steps.len() == 1 || steps.len() > MAX_STEPS {
        return None;
    }
    if let (Some(rest), Some(stopped)) = (pass.rest.take(), steps.last_mut()) {
        *stopped = rest;
    }
    if let Some(returned) = pass.returned.take()
        && let Some(Step::Copied { created, .. }) = steps.last_mut()
    {
        *created = returned;
    }
    match steps.last_mut()? {
        Step::Trashed(item) => item.folder = pass.folder.take().map(Box::new).or(item.folder.take()),
        step if !pass.unsaved && !may_work(step, mounts) => return None,
        _ => {}
    }
    let mut left = Entry { op: entry.op.clone(), steps };
    let moved = RebaseMap::new(pass.changes.iter().map(|(old, new)| (old, new)));
    left.rebase_with(&mut |identity| moved.moved(identity));
    Some(left)
}

// Count the moves or Trash restores. A Replace that moved a file also has a Trash step for the old file.
fn items(entry: &Entry, landed: &[usize]) -> (usize, usize) {
    let moved = |step: &Step| matches!(step, Step::Moved { .. });
    let trashed = |step: &Step| matches!(step, Step::Trashed(_));
    let item: &dyn Fn(&Step) -> bool = if entry.steps.iter().any(moved) { &moved } else { &trashed };
    let back = landed.iter().filter(|at| item(&entry.steps[**at])).count();
    (back, entry.steps.iter().filter(|step| item(step)).count())
}

pub(in crate::backend::undo) struct RetryList {
    entry: Entry,
    changes: Vec<(ItemIdentity, ItemIdentity)>,
    shared: Shared,
    order: ClaimOrder,
    _lists: Option<ListHold>,
}

impl RetryList {
    pub(in crate::backend::undo) fn save(&self) -> Result<bool, ()> {
        undoshare::put_back(&self.shared, Some(&self.entry), &self.changes, self.order)
    }
}

impl Journal {
    // Files what the pass left, and says in the error that Undo can be tried again only when that is so.
    pub(super) fn refused(
        &mut self,
        entry: &Entry,
        tried: bool,
        mut pass: PassOut,
        shared: Option<(&Shared, ClaimOrder, Option<ListHold>)>,
        mounts: &str,
        mut error: FleaError,
    ) -> UndoFailure {
        // A copy may be the only complete version, or a stranded item may live under a third name.
        let incomplete = matches!(
            error.where_.as_str(),
            crate::backend::homerestore::INCOMPLETE | crate::backend::homerestore::RESTORED_UNCONFIRMED
        );
        if incomplete {
            error.where_ = "undo".into();
        }
        let mut left = if pass.retry_safe && !incomplete && !matches!(error.where_.as_str(), KEPT | STRANDED) {
            left(entry, tried, &mut pass, mounts)
        } else {
            None
        };
        let kept = match shared {
            None => left.map(|left| self.entries.push(left)).is_some(),
            Some((shared, claimed, lists)) => {
                // The file holds no manifest, so this process keeps the ones the claim took out.
                for step in left.iter_mut().flat_map(|left| &mut left.steps) {
                    if let Step::Copied { manifest, manifest_nonce: Some(nonce), .. } = step
                        && let Some(handle) = manifest.as_ref().filter(|handle| !handle.requires_records())
                    {
                        let elsewhere = handle.elsewhere();
                        self.manifests.insert(*nonce, handle.clone());
                        *manifest = Some(elsewhere);
                    }
                }
                match undoshare::put_back(shared, left.as_ref(), &pass.changes, claimed) {
                    Ok(kept) => kept,
                    Err(()) => {
                        let retry = left.filter(|entry| pass.unsaved && entry.steps.last().is_some_and(super::super::list::is_list));
                        if let Some(entry) = retry {
                            self.retry_list = Some(RetryList {
                                entry, changes: pass.changes, shared: shared.clone(), order: claimed, _lists: lists,
                            });
                            true
                        } else {
                            false
                        }
                    }
                }
            }
        };
        let (completed, total) = pass.landed.as_deref()
            .map_or((0, 0), |steps| items(entry, steps));
        UndoFailure { error, progress: UndoProgress { retry: kept, completed, total } }
    }
}
