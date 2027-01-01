// The undo journal, designed in from the first operation, which is why nothing in Flea needs a confirm dialog.
use crate::backend::renamecompat::rename_path;
use crate::backend::trash;
use crate::error::FleaError;
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

#[path = "undoidentity.rs"]
mod identity;
pub(crate) use identity::born_differs;
pub use identity::ItemIdentity;

// The entry a pasted image journals under: undo and redo judge its MadeFile unlike New File's.
pub(crate) const PASTE_OP: &str = "paste";

// One reversible step. An operation is a list of these, reversed newest first.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    // A rename or a move: the entry now lives at `to` and came from `from`; rename_fat says a cross-device redo writes the names below the top as the card's Rename.
    Moved {
        from: PathBuf,
        to: PathBuf,
        before: ItemIdentity,
        after: ItemIdentity,
        rename_fat: bool,
    },
    // This operation created `path`, so reversing it removes that path.
    #[cfg_attr(not(test), allow(dead_code))]
    Created {
        path: PathBuf,
    },
    // Paste as made `path` a link: undo removes it only while it is still that link.
    Linked {
        path: PathBuf,
        identity: ItemIdentity,
        source: PathBuf,
        kind: super::link::LinkKind,
    },
    // manifest_nonce keys the recording backend's in-memory manifest; a merge top refuses the whole-tree fallback instead; rename_fat says redo writes the names below the top as the card's Rename gave them.
    // A merge from a regular file is a many-file copy, and that file lists it, see undolist.rs.
    Copied {
        from: PathBuf,
        to: PathBuf,
        source: ItemIdentity,
        created: ItemIdentity,
        manifest: Option<super::copymanifest::Handle>,
        manifest_nonce: Option<u64>,
        merge: bool,
        rename_fat: bool,
    },
    // This operation made the empty directory `path`; reversing it removes it only while it is still
    // empty, because anything inside it now was put there by someone else, never by this operation.
    MadeDir {
        path: PathBuf,
        identity: ItemIdentity,
    },
    // A merge move removed this emptied source folder; undo recreates it with its mode first.
    RemovedEmptyDir {
        path: PathBuf,
        mode: u32,
    },
    // New File is removable only while it stays empty, a pasted image only while the name holds it untouched.
    MadeFile {
        path: PathBuf,
        identity: ItemIdentity,
    },
    // This operation trashed what was at `original`, and the trash holds it under `uri`.
    Trashed(trash::Entry),
    // Permissions batch: each step pins dev, inode, birth time, inode generation and mode, so a replaced path is skipped.
    Mode {
        path: PathBuf,
        before: u32,
        after: u32,
        dev: u64,
        ino: u64,
        born: Option<(u64, u32)>,
        generation: Option<u64>,
    },
    // A too-big push leaves this payload-free barrier in the shared doc; no window keeps the entry. Before other steps it marks what a refused Undo left.
    Barrier,
    Tags {
        path: PathBuf,
        before: Option<Vec<u8>>,
        after: Option<Vec<u8>>,
        dev: u64,
        ino: u64,
        born: Option<(u64, u32)>,
        generation: Option<u64>,
    },
}

#[path = "undoentry.rs"]
mod entry_types;
pub use entry_types::Entry;
use entry_types::{is_barrier, placeholder_op};
pub(crate) use entry_types::{Reached, UndoToken};

// The operations design's own number: a 50-entry ring; the cap also bounds the session file.
pub(crate) const DEPTH: usize = 50;

pub struct Journal {
    pub(crate) deferred: Option<Vec<super::renamework::Publication>>,
    entries: Vec<Entry>,
    revision: u64,
    recorded: Option<UndoToken>,
    // Entries a busy shared lock turned away, filed in order before any later entry.
    pending: Vec<Entry>,
    retry_list: Option<pass::RetryList>,
    redo: Vec<Result<super::redo::Replay, FleaError>>,
    shared: Option<super::undoshare::Shared>,
    // Entries queue behind open trash or rename reservations, so they file in acceptance order.
    gate: super::journalgate::Gate,
    // Paths the last reversal touched, so a session patches its index; cleared on take and on entry.
    last_touched: Reached,
    // Manifests by nonce for entries this backend recorded; a claim elsewhere finds no key and falls back.
    manifests: std::collections::HashMap<u64, super::copymanifest::Handle>,
    next_nonce: u32,
    // Random per journal, so two journals in one process never mint the same nonce.
    nonce_high: u32,
    // Where this history's lists are, and whether an undo or redo may have left one unnamed; see undolist.rs.
    lists: Option<PathBuf>,
    stale_lists: bool,
    local: list::Local,
}

impl Journal {
    // The paths one journal entry's steps touch, with tag changes tracked separately.
    pub(crate) fn touched_paths(steps: &[Step]) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for step in steps {
            match step {
                Step::Moved { from, to, .. } => {
                    out.push(from.clone());
                    out.push(to.clone());
                }
                // Every file of a list is in one folder, so one name in it stands for them all.
                Step::Copied { from, to, .. } if list::is_list(step) => {
                    out.push(to.join(from.file_name().unwrap_or_default()))
                }
                Step::Copied { to, .. } => out.push(to.clone()),
                Step::MadeDir { path, .. }
                | Step::MadeFile { path, .. }
                | Step::Created { path, .. }
                | Step::RemovedEmptyDir { path, .. }
                | Step::Linked { path, .. }
                | Step::Mode { path, .. } => out.push(path.clone()),
                Step::Trashed(entry) => out.push(entry.original.clone()),
                Step::Tags { .. } | Step::Barrier => {}
            }
        }
        out
    }

    // Takes the last reversal's paths, leaving none behind for the next take.
    pub(crate) fn take_last_touched(&mut self) -> Reached {
        std::mem::take(&mut self.last_touched)
    }
    pub fn new() -> Journal {
        Journal {
            deferred: None,
            entries: Vec::new(),
            revision: 0,
            recorded: None,
            pending: Vec::new(),
            retry_list: None,
            redo: Vec::new(),
            shared: None,
            gate: Default::default(),
            last_touched: Reached::default(),
            manifests: std::collections::HashMap::new(),
            next_nonce: 0,
            nonce_high: nonce_high_once(),
            lists: None,
            stale_lists: false,
            local: Default::default(),
        }
    }

    // Production attaches the session journal file; a refused directory keeps the in-memory one.
    pub(crate) fn attach_shared(&mut self) {
        if self.shared.is_none() {
            self.shared = super::undoshare::Shared::from_env();
            self.attach_lists(list::session());
        }
        self.drain_local();
    }

    #[cfg(test)]
    pub(crate) fn attach_test_shared(&mut self, dir: std::path::PathBuf) {
        self.shared = super::undoshare::Shared::at(dir.clone());
        self.attach_lists(Some(dir));
        self.drain_local();
    }

    // Entries pushed before the attach join the shared doc oldest first, so none strands locally.
    fn drain_local(&mut self) {
        if self.shared.is_none() || self.entries.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.entries);
        for entry in pending {
            self.push(entry);
        }
    }

    // Test-only: production reads the journal by undoing it, never by asking how deep it is.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn rebase(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        for entry in &mut self.entries {
            entry.rebase(old, new);
        }
        for replay in self.redo.iter_mut().flatten() {
            replay.rebase(old, new);
        }
    }

    pub(super) fn rebase_redone(
        &mut self,
        changes: &[(ItemIdentity, ItemIdentity)],
        recreated: &[(super::undorebase::CompactPath, ItemIdentity, ItemIdentity)],
        hardlinks: &[(ItemIdentity, ItemIdentity)],
        failed: bool,
    ) {
        if changes.is_empty() && (failed || recreated.is_empty() || self.redo.is_empty()) {
            return;
        }
        let (mut map, incomplete) = if failed {
            (
                super::undorebase::RebaseMap::split_compact_with_links(
                    changes.iter().map(|(old, new)| (old, new)),
                    std::iter::empty(),
                    super::undorebase::DiskLinks::default(),
                ),
                true,
            )
        } else {
            super::undorebase::RebaseMap::for_local_redo(changes, recreated, hardlinks, &self.redo)
        };
        if map.has_changes() {
            for entry in &mut self.entries {
                entry.rebase_with(&mut |identity| map.moved(identity));
            }
        }
        if incomplete {
            map.mark_list_failed(None);
        } else if !map.is_empty() {
            for replay in self.redo.iter_mut().rev().flatten() {
                if replay.rebase_redo(&mut map).is_err() {
                    map.mark_list_failed(None);
                    break;
                }
            }
        }
        if map.list_update_failed() {
            for replay in self.redo.iter().flatten() {
                for nonce in replay.lists() {
                    map.mark_list_failed(Some(nonce));
                }
            }
        }
        if map.has_changes() {
            list::moved_except(&map);
        }
        if map.list_update_failed() {
            self.redo.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn test_push_redo(&mut self, replay: super::redo::Replay) {
        self.redo.push(Ok(replay));
    }
    #[cfg(test)]
    pub(crate) fn test_redo_steps(&self, at: usize) -> Option<super::redo::SavedSteps> {
        self.redo
            .get(at)
            .and_then(|r| r.as_ref().ok())
            .map(|r| r.steps_data().1)
    }
    #[cfg(test)]
    pub(crate) fn test_rebase_redone(
        &mut self,
        changes: &[(ItemIdentity, ItemIdentity)],
        recreated: &[(PathBuf, ItemIdentity, ItemIdentity)],
    ) {
        let mut pool = super::undorebase::PathPool::default();
        let compact: Vec<_> = recreated
            .iter()
            .map(|(p, o, n)| (pool.intern(p), o.clone(), n.clone()))
            .collect();
        self.rebase_redone(changes, &compact, &[], false);
    }
}

// The shelf's one step back shares this no-clobber rename, its process having exited by then.
pub fn move_back(to: &std::path::Path, from: &std::path::Path) -> Result<(), FleaError> {
    rename_path(to, from)
}

fn err(msg: &str) -> FleaError {
    FleaError {
        where_: "undo".to_string(),
        path: String::new(),
        msg: msg.to_string(),
    }
}

#[path = "undosteps.rs"]
mod steps;
pub(super) use steps::moved_with_identity;
#[cfg(test)]
pub use steps::{copied, copied_partial};
pub use steps::{copied_as, merged_partial, moved};
#[path = "undofiling.rs"]
mod filing;
#[path = "undopass.rs"]
mod pass;
pub(crate) use pass::{ClaimedUndo, UndoFailure};
#[path = "leafclaim.rs"]
pub(crate) mod leafclaim;
#[path = "undolist.rs"]
pub(crate) mod list;
#[path = "undopair.rs"]
mod pair;
#[path = "privatedir.rs"]
pub(crate) mod privatedir;
#[path = "undoreverse.rs"]
mod reversal;
pub(crate) use reversal::restore_mode;
#[cfg(test)]
pub(crate) use reversal::{newer_inside, reverse};

#[cfg(test)]
#[path = "undofolder_tests.rs"]
mod folder_tests;
#[cfg(test)]
#[path = "undo_tests.rs"]
mod tests;

#[path = "undojobs.rs"]
mod jobs;

#[path = "undononce.rs"]
mod nonce;
use nonce::nonce_high_once;

#[cfg(test)]
#[path = "undo_job_tests.rs"]
mod job_tests;
