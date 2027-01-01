// One undo history for every Flea window; see AGENTS.md "Write operations and the undo journal".
use super::undorebase::RebaseMap;
use super::undostage::Staged;
use crate::backend::redo::{Folders, Replay};
use crate::backend::undo::{Entry, ItemIdentity, Step, DEPTH};
use crate::error::FleaError;

// A closed stderr pipe must never unwind publication or detach its journal history.
fn diagnostic(message: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr().lock(), "flea: {message}");
}

// Past twice the largest benched tree in manifest bytes the file is foreign, as copymanifest refuses its stream.
pub(crate) const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
// The redo stack is unbounded in memory, but a file without a cap is not, so it caps here.
const MAX_REDOS: usize = 50;
pub(crate) const JOURNAL_FILE: &str = "undo-journal";
const LOCK_FILE: &str = "undo-journal.lock";
const DIR_MODE: u32 = 0o700;

#[path = "undoshareio.rs"]
mod io;
pub(crate) use io::Shared;
use io::{load, load_text, read_text, store, trimmed_to_fit, validate_dir};

#[path = "undosharelock.rs"]
mod sharelock;
use sharelock::lock;
#[cfg(test)]
pub(crate) use sharelock::lock_is_held;
#[path = "undoclaims.rs"]
mod claims;
#[path = "undoshareredo.rs"]
mod redone;
#[cfg(test)]
pub(crate) use redone::{claim_redo, finish_redone, on_before_finish_lock};
pub(crate) use redone::{redo_info, redo_newest};

// A stored Err replay answers its error when taken, exactly as the in-memory pop answers it.
pub(crate) enum StoredRedo {
    Ok(Replay),
    Err(FleaError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClaimOrder {
    pub(crate) generation: u64,
    pub(crate) sequence: u64,
}

pub(crate) struct Doc {
    pub undo: Vec<Entry>,
    pub redo: Vec<StoredRedo>,
    // Counts new operations and Redos; overlapping Undo claims must each keep their Redo.
    pub push_gen: u64,
    // Job offers expire on claims and replay publication as well as new pushes.
    pub job_gen: u64,
}

pub(crate) enum PushResult {
    Stored,
    TooBig,
}

pub(crate) fn push_entry(shared: &Shared, entry: &Entry) -> Result<PushResult, ()> {
    push_entry_generation(shared, entry).map(|(result, _)| result)
}

pub(crate) fn push_entry_generation(
    shared: &Shared,
    entry: &Entry,
) -> Result<(PushResult, Option<u64>), ()> {
    if entry.steps.is_empty() {
        return Ok((PushResult::Stored, None));
    }
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut map = RebaseMap::new(entry.steps.iter().filter_map(|step| match step {
        Step::Moved { before, after, .. } => Some((before, after)),
        _ => None,
    }));
    // A newer file is unavailable, never rewritten: the caller falls back to memory.
    let mut staged = load(shared, &mut map)?;
    staged.push_undo(entry, DEPTH);
    staged.clear_redo();
    staged.push_gen = staged.push_gen.wrapping_add(1);
    staged.job_gen = staged.job_gen.wrapping_add(1);
    if !trimmed_to_fit(&mut staged) {
        return Ok((PushResult::TooBig, None));
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok((PushResult::Stored, Some(staged.job_gen)))
}

// Every nonce the doc still names, so a journal drops handles for entries it no longer holds.
pub(crate) fn live_nonces(shared: &Shared) -> Option<std::collections::HashSet<u64>> {
    let _guard = lock(shared)
        .map_err(|msg| diagnostic(format_args!("{}", msg)))
        .ok()?;
    Some(load(shared, &mut RebaseMap::unmoved()).ok()?.live_nonces())
}

// One locked read-modify-write pops the newest entry; the generation lets finish drop a stale replay.
#[cfg(test)]
pub(crate) fn claim_undo(shared: &Shared) -> Result<Option<(Entry, u64)>, ()> {
    claim_undo_matching(shared, None, true)
        .map(|claim| claim.map(|(entry, order)| (entry, order.generation)))
        .map_err(|_| ())
}

#[derive(Debug)]
pub(crate) enum ClaimError {
    History,
    Lists,
}

impl From<()> for ClaimError {
    fn from((): ()) -> Self {
        Self::History
    }
}

pub(crate) fn claim_undo_matching(
    shared: &Shared,
    token: Option<&super::undo::UndoToken>,
    lists_held: bool,
) -> Result<Option<(Entry, ClaimOrder)>, ClaimError> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &mut RebaseMap::unmoved())?;
    if token.is_some_and(|key| key.generation != Some(staged.job_gen)) {
        return Ok(None);
    }
    let claimed = staged.newest_undo()?;
    if token.is_some_and(|key| claimed.as_ref() != Some(&key.entry)) {
        return Ok(None);
    }
    let Some(entry) = claimed else {
        return Ok(None);
    };
    if !lists_held && entry.steps.iter().any(super::undo::list::needs_sweep_lock) {
        return Err(ClaimError::Lists);
    }
    staged.job_gen = staged.job_gen.wrapping_add(1);
    let order = staged.drop_newest_undo().unwrap_or(ClaimOrder {
        generation: staged.push_gen,
        sequence: staged.job_gen,
    });
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(Some((entry, order)))
}

// A replay lands only if neither a fresh operation nor a Redo added an entry since claim.
pub(crate) fn finish_undone(
    shared: &Shared,
    undone: Option<(Entry, Folders)>,
    changes: &[(ItemIdentity, ItemIdentity)],
    claimed_gen: u64,
) -> Result<(), ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(
        shared,
        &mut RebaseMap::new(changes.iter().map(|(old, new)| (old, new))),
    )?;
    if let Some((entry, folders)) = undone
        && staged.push_gen == claimed_gen
    {
        match Replay::capture(entry, folders) {
            Some(Ok(replay)) => staged.push_redo(&StoredRedo::Ok(replay), MAX_REDOS),
            Some(Err(error)) => staged.push_redo(&StoredRedo::Err(error), MAX_REDOS),
            None => {}
        }
    }
    if !trimmed_to_fit(&mut staged) && staged.drop_newest_redo() {
        // The replay alone overflowed; keep history without it rather than publishing oversize.
        staged.trim_to(MAX_FILE_BYTES);
    }
    if !staged.fits(MAX_FILE_BYTES) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(())
}

// Returns a refused Undo at its place among concurrent claims. A push or Redo makes the claim stale.
pub(crate) fn put_back(
    shared: &Shared,
    left: Option<&Entry>,
    changes: &[(ItemIdentity, ItemIdentity)],
    order: ClaimOrder,
) -> Result<bool, ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(
        shared,
        &mut RebaseMap::new(changes.iter().map(|(old, new)| (old, new))),
    )?;
    let left = left.filter(|_| staged.push_gen == order.generation);
    if let Some(entry) = left {
        staged.return_undo(entry, order, DEPTH);
        staged.job_gen = staged.job_gen.wrapping_add(1);
    }
    if !trimmed_to_fit(&mut staged) {
        return Ok(false);
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(left.is_some() && staged.kept_claim(order))
}

#[cfg(test)]
#[path = "undoshare_tests.rs"]
mod tests;
