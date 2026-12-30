// Redo over the shared history: what is there to redo, its claim, and the entry that comes back.
use super::{diagnostic, load, lock, store, trimmed_to_fit, ClaimError, Shared, StoredRedo};
use crate::backend::redo::Ran;
use crate::backend::undo::{Entry, ItemIdentity, DEPTH};
use crate::backend::undorebase::RebaseMap;
use crate::error::FleaError;

// One constructor for every redo refusal, so the two sentences stay byte-identical.
fn redo_error(msg: &str) -> FleaError {
    FleaError { where_: "redo".into(), path: String::new(), msg: msg.into() }
}

pub(crate) fn redo_info(shared: &Shared) -> Result<(String, usize), FleaError> {
    let _guard = lock(shared).map_err(|msg| {
        diagnostic(format_args!("{}", msg));
        redo_error("the undo history could not be read")
    })?;
    let newest = load(shared, &RebaseMap::unmoved()).and_then(|staged| staged.newest_redo());
    match newest.map_err(|()| redo_error("the undo history could not be read"))? {
        Some(StoredRedo::Ok(replay)) => Ok((replay.op().to_string(), replay.len())),
        Some(StoredRedo::Err(error)) => {
            Err(FleaError { where_: "redo".into(), path: error.path, msg: error.msg })
        }
        None => Err(redo_error("there is nothing to redo")),
    }
}

#[cfg(test)]
pub(crate) fn claim_redo(shared: &Shared) -> Result<Option<StoredRedo>, ()> {
    claim_redo_with_lists(shared, true).map_err(|_| ())
}

fn claim_redo_with_lists(shared: &Shared, lists_held: bool) -> Result<Option<StoredRedo>, ClaimError> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::unmoved())?;
    let claimed = staged.newest_redo()?;
    if !lists_held && matches!(&claimed, Some(StoredRedo::Ok(replay)) if replay.steps().any(crate::backend::undo::list::needs_sweep_lock)) {
        return Err(ClaimError::Lists);
    }
    if claimed.is_some() {
        staged.drop_newest_redo();
        staged.job_gen = staged.job_gen.wrapping_add(1);
        store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    }
    Ok(claimed)
}

// Mirrors Journal::redo's tail: the redone entry rejoins the undo stack, and a failed redo clears it.
pub(crate) fn finish_redone(shared: &Shared, entry: Entry, changes: &[(ItemIdentity, ItemIdentity)], failed: bool) -> Result<(), ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::new(changes.iter().map(|(old, new)| (old, new))))?;
    if !entry.steps.is_empty() {
        staged.push_gen = staged.push_gen.wrapping_add(1);
        staged.job_gen = staged.job_gen.wrapping_add(1);
        staged.push_undo(&entry, DEPTH);
    }
    if failed {
        staged.clear_redo();
    }
    if !trimmed_to_fit(&mut staged) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(())
}

pub(crate) fn redo_newest(slot: &mut Option<Shared>, lists_held: bool, id: usize, cancel: &std::sync::atomic::AtomicBool,
    tx: &std::sync::mpsc::Sender<crate::backend::opsreq::OpMsg>) -> (Result<String, FleaError>, crate::backend::undo::Reached) {
    let Some(shared) = slot.clone() else {
        return (Err(redo_error("there is nothing to redo")), Default::default());
    };
    let claimed = match claim_redo_with_lists(&shared, lists_held) {
        Ok(claimed) => claimed,
        Err(ClaimError::Lists) => {
            return (Err(redo_error("the undo lists could not be locked; try again")), Default::default());
        }
        Err(ClaimError::History) if shared.contended() => {
            return (
                Err(redo_error("the undo history is busy; try again")),
                Default::default(),
            );
        }
        Err(ClaimError::History) => {
            *slot = None;
            return (Err(redo_error("the undo history could not be read")), Default::default());
        }
    };
    let replay = match claimed {
        Some(StoredRedo::Ok(replay)) => replay,
        Some(StoredRedo::Err(error)) => return (Err(error), Default::default()),
        None => return (Err(redo_error("there is nothing to redo")), Default::default()),
    };
    let Ran { mut entry, changes, result, left, mut records } = replay.run(id, cancel, tx);
    records.persist(Some(&shared.dir), &mut entry.steps);
    let failed = result.is_err();
    // The entry moves into the shared doc, so its paths are read before the finish takes it.
    let touched = crate::backend::undo::Reached { left, ..crate::backend::undo::Reached::of(&entry.steps) };
    let _ = finish_redone(&shared, entry, &changes, failed);
    (result, touched)
}
