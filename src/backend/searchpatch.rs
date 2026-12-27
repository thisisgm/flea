// A session's own-write and watch patches; one that lands while the walk runs waits for it, because the walk would push the same rows again.
use crate::backend::searchdelta::PatchImpact;
use crate::backend::searchindex::Patch;
use crate::backend::searchsession::{AnswerDebt, Session};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

impl Session {
    // Patches the index for a backend write under the scope; true only when the index changed.
    #[cfg(test)]
    pub(crate) fn patch_after_write(&mut self, path: &Path) -> bool {
        self.patch_after_writes(&[path.to_path_buf()])
    }

    // A file two levels down patches its own directory, once however many items landed in it, so a big paste costs one scan per folder.
    pub(crate) fn patch_after_writes(&mut self, paths: &[PathBuf]) -> bool {
        let dirs: BTreeSet<&Path> = paths.iter().filter_map(|path| path.strip_prefix(&self.scope).ok())
            .map(|rel| rel.parent().unwrap_or(Path::new(""))).collect();
        let track_metadata = self.watch.is_none()
            && self.standing.as_ref().is_some_and(|(_, query, _)| !query.is_empty());
        let mut patched = false;
        let mut checked = false;
        for dir in dirs {
            match self.patch_directory(dir) {
                Patch::Changed => {
                    patched = true;
                    checked = true;
                }
                Patch::Unchanged => checked = true,
                Patch::Skipped => {}
            }
        }
        if track_metadata && checked {
            // Remote scopes have no recursive watch to report metadata-only own writes.
            let delta = self.pending_delta.get_or_insert_with(Default::default);
            delta.touched.extend(paths.iter()
                .filter_map(|path| path.strip_prefix(&self.scope).ok())
                .map(Path::to_path_buf));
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
        self.patch_now(rel, None)
    }

    // Watch-triggered patch: returns true only when directory membership or row flags actually changed.
    pub(crate) fn patch_watch(&mut self, rel: &Path, impact: &mut PatchImpact) -> bool {
        if self.unmounted || self.walking() { return false; }
        self.patch_now(rel, Some(impact)) == Patch::Changed
    }

    // A patch taken after a cancel locks the index, and a walker takes that lock to push, so the walker sees the cancel first and pushes nothing.
    fn patch_now(&mut self, rel: &Path, impact: Option<&mut PatchImpact>) -> Patch {
        if self.unmounted { return Patch::Skipped; }
        self.sync_refreshed_body();
        let mut index = self.index.lock().unwrap();
        let watch = self.watch.as_ref().map(|watch| watch.core.as_ref());
        let mut own_impact = impact.is_none().then(|| {
            PatchImpact::new(self.standing.as_ref().map(|(_, query, _)| query.as_str()))
        });
        let outcome = index.patch_watched_inner(
            &self.scope, rel, self.hidden, &self.body, watch, impact.or(own_impact.as_mut()),
        );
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
            taken |= self.patch_now(&rel, None) != Patch::Skipped;
        }
        taken
    }
}

#[cfg(test)]
#[path = "searchpatch_tests.rs"]
mod tests;
