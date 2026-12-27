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

// The codec bounds an op name, so a barrier truncates an over-long one to fit it.
const MAX_OP_LEN: usize = 128;

// The codec refuses an over-long op, so the marker carries the fitting prefix.
fn placeholder_op(op: &str) -> String {
    let short: String = op.chars().take(MAX_OP_LEN).collect();
    if short.is_empty() {
        "operation".to_string()
    } else {
        short
    }
}

// A barrier is one payload-free step and nothing else, so a mixed entry never matches.
fn is_barrier(entry: &Entry) -> bool {
    matches!(&entry.steps[..], [Step::Barrier])
}

// One user-visible operation, however many steps it took, named the way the status bar already named it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub op: String,
    pub steps: Vec<Step>,
}

impl Entry {
    pub(crate) fn rebase(&mut self, old: &ItemIdentity, new: &ItemIdentity) {
        self.rebase_with(&mut |identity| {
            if identity.unchanged_for_move(old) {
                *identity = new.clone();
            }
        });
    }

    pub(crate) fn rebase_with(&mut self, change: &mut impl FnMut(&mut ItemIdentity)) {
        for step in &mut self.steps {
            super::undorebase::rebase_step(step, change);
        }
    }
}

// The operations design's own number: a 50-entry ring; the cap also bounds the session file.
pub(crate) const DEPTH: usize = 50;

// What one journal entry's steps reached: the paths whose directory changed, and the files whose tags changed alone.
#[derive(Default)]
pub(crate) struct Reached {
    pub dirs: Vec<std::path::PathBuf>,
    pub tags: Vec<std::path::PathBuf>,
    // What a finished redo could not clean up, said beside its success; empty when there is nothing to say.
    pub left: String,
    // The lists a finished redo made, which its history entry names by now.
    pub(super) lists: Vec<u64>,
}

impl Reached {
    pub(crate) fn of(steps: &[Step]) -> Reached {
        let tags = steps
            .iter()
            .filter_map(|step| {
                if let Step::Tags { path, .. } = step {
                    Some(path.clone())
                } else {
                    None
                }
            })
            .collect();
        Reached {
            dirs: Journal::touched_paths(steps),
            tags,
            left: String::new(),
            lists: list::nonces(steps),
        }
    }
}

pub(crate) struct UndoToken {
    pub(crate) generation: Option<u64>,
    pub(crate) entry: Entry,
    revision: u64,
}

pub struct Journal {
    pub(crate) deferred: Option<Vec<super::renamework::Publication>>,
    entries: Vec<Entry>,
    revision: u64,
    recorded: Option<UndoToken>,
    // Entries a busy shared lock turned away, filed in order before any later entry.
    pending: Vec<Entry>,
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
}

impl Journal {
    // The paths one journal entry's steps touch; a tag step leaves every directory as it was, so Reached carries it apart.
    pub(crate) fn touched_paths(steps: &[Step]) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for step in steps {
            match step {
                Step::Moved { from, to, .. } => {
                    out.push(from.clone());
                    out.push(to.clone());
                }
                // Every file of a list is in one folder, so one name in it stands for them all.
                Step::Copied { from, to, .. } if list::is_list(step) => out.push(to.join(from.file_name().unwrap_or_default())),
                Step::Copied { to, .. } => out.push(to.clone()),
                Step::MadeDir { path, .. }
                | Step::MadeFile { path, .. }
                | Step::Created { path, .. }
                | Step::RemovedEmptyDir { path, .. } => out.push(path.clone()),
                Step::Linked { path, .. } => out.push(path.clone()),
                Step::Trashed(entry) => out.push(entry.original.clone()),
                Step::Mode { .. } | Step::Tags { .. } | Step::Barrier => {}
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
            redo: Vec::new(),
            shared: None,
            gate: Default::default(),
            last_touched: Reached::default(),
            manifests: std::collections::HashMap::new(),
            next_nonce: 0,
            nonce_high: nonce_high_once(),
            lists: None,
            stale_lists: false,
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
}

// The shelf's one step back shares this no-clobber rename, its process having exited by then.
pub fn move_back(to: &std::path::Path, from: &std::path::Path) -> Result<(), FleaError> {
    rename_path(to, from)
}

pub fn copied(
    from: &std::path::Path,
    to: &std::path::Path,
    source: ItemIdentity,
) -> Result<Step, FleaError> {
    Ok(copied_as(from, to, source, ItemIdentity::inspect(to)?))
}

// The plain copy step for a destination the caller already inspected, so a batch reading the mount table once builds the same step.
pub fn copied_as(
    from: &std::path::Path,
    to: &std::path::Path,
    source: ItemIdentity,
    created: ItemIdentity,
) -> Step {
    Step::Copied {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        source,
        created,
        manifest: None,
        manifest_nonce: None,
        merge: false,
        rename_fat: false,
    }
}

// A failed or cancelled tree copy carries what it managed to create; a success keeps the plain step.
pub fn copied_partial(
    from: &std::path::Path,
    to: &std::path::Path,
    source: ItemIdentity,
    manifest: Option<super::copymanifest::Handle>,
) -> Result<Step, FleaError> {
    Ok(Step::Copied {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        source,
        created: ItemIdentity::inspect(to)?,
        manifest,
        manifest_nonce: None,
        merge: false,
        rename_fat: false,
    })
}

// A merge top journals what it created the same way, but never takes the whole-tree fallback.
pub fn merged_partial(
    from: &std::path::Path,
    to: &std::path::Path,
    source: ItemIdentity,
    manifest: Option<super::copymanifest::Handle>,
) -> Result<Step, FleaError> {
    let mut step = copied_partial(from, to, source, manifest)?;
    if let Step::Copied { merge, .. } = &mut step {
        *merge = true;
    }
    Ok(step)
}

pub fn moved(
    from: &std::path::Path,
    to: &std::path::Path,
    before: ItemIdentity,
) -> Result<Step, FleaError> {
    let after = ItemIdentity::inspect(to)?;
    Ok(moved_with_identity(from, to, before, after))
}

pub(super) fn moved_with_identity(
    from: &std::path::Path,
    to: &std::path::Path,
    before: ItemIdentity,
    after: ItemIdentity,
) -> Step {
    Step::Moved {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        before,
        after,
        rename_fat: false,
    }
}

fn err(msg: &str) -> FleaError {
    FleaError {
        where_: "undo".to_string(),
        path: String::new(),
        msg: msg.to_string(),
    }
}

#[path = "undofiling.rs"]
mod filing;
#[path = "undopass.rs"]
mod pass;
pub(crate) use pass::{ClaimedUndo, UndoFailure};
#[path = "undolist.rs"]
pub(crate) mod list;
#[path = "leafclaim.rs"]
pub(crate) mod leafclaim;
#[path = "privatedir.rs"]
pub(crate) mod privatedir;
#[path = "undopair.rs"]
mod pair;
#[path = "undoreverse.rs"]
mod reversal;
pub(crate) use reversal::restore_mode;
#[cfg(test)]
pub(crate) use reversal::{newer_inside, reverse};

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
