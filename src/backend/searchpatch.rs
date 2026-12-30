// A session's own-write and watch patches; one that lands while the walk runs waits for it, because the walk would push the same rows again.
use crate::backend::searchdelta::PatchImpact;
use crate::backend::searchindex::Patch;
use crate::backend::searchsession::{AnswerDebt, Session};
use crate::backend::searchwatch::RowTouch;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::events::{Event, Sender};
use super::{iomount, searchindex};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

pub(super) type Read = Result<Option<super::searchread::Directory>, crate::error::FleaError>;

struct Pending {
    epoch: u64,
    reply: Receiver<Option<(PathBuf, Read)>>,
}

// Only this session owns the receiver. A late wake cannot deliver rows to another scope.
pub(crate) struct FolderPatch {
    events: Sender<Event>,
    pending: Option<Pending>,
    dirty: bool,
}

impl FolderPatch {
    pub(crate) fn new(events: Sender<Event>) -> Self {
        Self { events, pending: None, dirty: false }
    }
}

impl Session {
    pub(crate) fn folder_changed(&mut self) {
        self.folder_listing = None;
        self.sync_refreshed_body();
        if !iomount::is_remote(&self.folder, &self.body) {
            self.patch_open_dir(&self.folder.clone());
            return;
        }
        self.folder_patch.dirty = true;
        self.start_folder_read();
    }

    fn start_folder_read(&mut self) {
        if self.unmounted || self.walking() || self.folder_patch.pending.is_some() || !self.folder_patch.dirty {
            return;
        }
        self.folder_patch.dirty = false;
        let Ok(rel) = self.folder.strip_prefix(&self.scope) else { return };
        let (scope, folder, rel) = (self.scope.clone(), self.folder.clone(), rel.to_path_buf());
        let body = self.body.clone();
        let events = self.folder_patch.events.clone();
        let Ok(epoch) = self.index.lock().map(|index| index.epoch) else { return };
        let (send, reply) = channel();
        let reader = std::thread::Builder::new().spawn(move || {
            let probe = folder.clone();
            let answer = iomount::call(&folder, &body, "search", move || {
                probe.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            }).ok().map(|directory| {
                let rel = if directory { rel } else { rel.parent().unwrap_or(Path::new("")).to_owned() };
                let read = searchindex::read_bounded(&scope.join(&rel), &body, rel.as_os_str().is_empty());
                (rel, read)
            });
            if send.send(answer).is_ok() {
                let _ = events.send(Event::SearchRefresh);
            }
        });
        if reader.is_ok() {
            self.folder_patch.pending = Some(Pending { epoch, reply });
        } else {
            self.folder_patch.dirty = true;
        }
    }

    // The snapshot belongs to the index. A query typed during the read uses the same index.
    pub(crate) fn finish_folder_read(&mut self) {
        let Some(pending) = self.folder_patch.pending.take() else { return };
        match pending.reply.try_recv() {
            Err(TryRecvError::Empty) => {
                self.folder_patch.pending = Some(pending);
                return;
            }
            Ok(Some((rel, read))) if !self.unmounted => {
                if !self.folder_patch.dirty && self.index.lock().is_ok_and(|index| index.epoch == pending.epoch) {
                    self.sizes.forget();
                    self.patch_now(&rel, None, Some(read));
                } else {
                    self.folder_patch.dirty = true;
                }
            }
            _ => {}
        }
        self.start_folder_read();
    }

    // Patches one directory's entries when the open folder's watch reports it; false when its mount does not answer.
    pub(crate) fn patch_open_dir(&mut self, path: &Path) -> bool {
        if path == self.folder {
            self.folder_listing = None;
        }
        if self.unmounted {
            return false;
        }
        self.sync_refreshed_body();
        let Ok(rel) = path.strip_prefix(&self.scope) else {
            return false;
        };
        let probe = path.to_path_buf();
        let Ok(is_dir) = crate::backend::iomount::call(path, &self.body, "search", move || {
            probe.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        }) else {
            return false;
        };
        // A reported file patches its own directory; a reported directory patches itself.
        self.patch(if is_dir {
            rel
        } else {
            rel.parent().unwrap_or(Path::new(""))
        })
    }
    // Patches the index for a backend write under the scope; true only when the index changed.
    #[cfg(test)]
    pub(crate) fn patch_after_write(&mut self, path: &Path) -> bool {
        self.patch_after_writes(&[path.to_path_buf()])
    }

    // A file two levels down patches its own directory, once however many items landed in it, so a big paste costs one scan per folder.
    pub(crate) fn patch_after_writes(&mut self, paths: &[PathBuf]) -> bool {
        let dirs: BTreeSet<&Path> = paths.iter().filter_map(|path| path.strip_prefix(&self.scope).ok())
            .map(|rel| rel.parent().unwrap_or(Path::new(""))).collect();
        let track_metadata = self.standing.as_ref().is_some_and(|(_, query, _)| !query.is_empty());
        let mut patched = false;
        let mut unwatched = BTreeSet::new();
        for dir in dirs {
            let covered = |session: &Self| session.watch.as_ref()
                .is_some_and(|watch| watch.core.covers_directory(dir));
            let covered_before = track_metadata && covered(self);
            let outcome = self.patch_directory(dir);
            patched |= outcome == Patch::Changed;
            if track_metadata && outcome != Patch::Skipped && (!covered_before || !covered(self)) {
                unwatched.insert(dir);
            }
        }
        if !unwatched.is_empty() {
            // A watch added during the patch missed the write, and nested remote directories stay unwatched.
            let pending = self.pending_delta.get_or_insert_with(Default::default);
            pending.update_touches(|touches| {
                for rel in paths.iter().filter_map(|path| path.strip_prefix(&self.scope).ok()) {
                    if unwatched.contains(rel.parent().unwrap_or(Path::new(""))) {
                        touches.record_row_touch(rel.to_path_buf(), RowTouch::OwnWrite);
                        if touches.touched_all {
                            break;
                        }
                    }
                }
            });
            if self.answer_debt == AnswerDebt::Clean {
                self.answer_debt = AnswerDebt::Owed(false);
            }
            return true;
        }
        patched
    }

    // One bounded directory patch invalidates held row ids while preserving unrelated blocks.
    pub(crate) fn patch(&mut self, rel: &Path) -> bool {
        self.patch_directory(rel) != Patch::Skipped
    }

    fn patch_directory(&mut self, rel: &Path) -> Patch {
        if self.unmounted { return Patch::Skipped; }
        // A change under the scope can move every folder size above it, whether or not the index takes the patch.
        self.sizes.forget();
        if self.walking() {
            self.pending_patches.insert(rel.to_path_buf());
            return Patch::Skipped;
        }
        self.patch_now(rel, None, None)
    }

    // Watch-triggered patch: returns true only when directory membership or row flags actually changed.
    pub(crate) fn patch_watch(&mut self, rel: &Path, impact: &mut PatchImpact) -> bool {
        if self.unmounted || self.walking() { return false; }
        self.patch_now(rel, Some(impact), None) == Patch::Changed
    }

    // A patch taken after a cancel locks the index, and a walker takes that lock to push, so the walker sees the cancel first and pushes nothing.
    fn patch_now(&mut self, rel: &Path, impact: Option<&mut PatchImpact>, ready: Option<Read>) -> Patch {
        if self.unmounted { return Patch::Skipped; }
        self.sync_refreshed_body();
        let mut index = self.index.lock().unwrap();
        let watch = self.watch.as_ref().map(|watch| watch.core.as_ref());
        let mut own_impact = impact.is_none().then(|| {
            PatchImpact::new(self.standing.as_ref().map(|(_, query, _)| query.as_str()))
        });
        let partial = index.partial_epoch;
        let asynchronous = ready.is_some();
        let outcome = index.patch_watched_inner(
            &self.scope, rel, self.hidden, &self.body, watch, impact.or(own_impact.as_mut()), ready,
        );
        // A failed async read can change coverage without changing a single row.
        if asynchronous && index.partial_epoch != partial && self.answer_debt == AnswerDebt::Clean {
            self.answer_debt = AnswerDebt::Owed(false);
        }
        if outcome != Patch::Changed {
            return outcome;
        }
        // A finished tag pass follows its rows to their new ids and queues the added ones; an unfinished one starts over.
        let added = self.tags.carry(&index);
        index.release_patch();
        drop(index);
        self.clear_matches();
        self.pending_rest = None;
        self.tags.read_added(added, &self.index, self.standing.as_ref().map(|(_, query, _)| query.as_str()));
        if let Some(impact) = own_impact {
            let prior_match = matches!(self.answer_debt, AnswerDebt::Owed(true));
            self.answer_debt = AnswerDebt::Owed(prior_match || impact.matched);
        }
        Patch::Changed
    }

    // The patches that waited for the walk, applied once its index is whole or its cancel is seen by every walker; true when the index took one.
    pub(crate) fn flush_patches(&mut self) -> bool {
        let mut taken = false;
        for rel in std::mem::take(&mut self.pending_patches) {
            taken |= self.patch_now(&rel, None, None) != Patch::Skipped;
        }
        self.start_folder_read();
        taken
    }
}

#[cfg(test)]
#[path = "searchpatch_tests.rs"]
mod tests;
