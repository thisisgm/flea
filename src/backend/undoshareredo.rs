// Redo over the shared history: what is there to redo, its claim, and the entry that comes back.
use super::{
    diagnostic, load, load_text, lock, read_text, store, trimmed_to_fit, ClaimError, Shared,
    StoredRedo,
};
use crate::backend::redo::Ran;
use crate::backend::undo::{list, Entry, ItemIdentity, DEPTH};
use crate::backend::undorebase::{Capture, CompactPath, DiskLinks, RebaseMap};
use crate::error::FleaError;
use std::fs::File;
use std::sync::Arc;

#[path = "undoshareredo_slice.rs"]
mod slice;
use slice::{find_redo_slice, parse_redo_array};

const MAX_CAPTURE_RETRIES: usize = 3;

#[cfg(test)]
type BeforeLockHook = Box<dyn FnMut(&std::path::Path, usize)>;

#[cfg(test)]
thread_local! {
    static BEFORE_LOCK: std::cell::RefCell<Option<BeforeLockHook>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) struct BeforeLockGuard;

#[cfg(test)]
impl Drop for BeforeLockGuard {
    fn drop(&mut self) {
        BEFORE_LOCK.with(|slot| *slot.borrow_mut() = None);
    }
}

#[cfg(test)]
pub(crate) fn on_before_finish_lock(
    hook: impl FnMut(&std::path::Path, usize) + 'static,
) -> BeforeLockGuard {
    BEFORE_LOCK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    BeforeLockGuard
}

// One constructor for every redo refusal, so the two sentences stay byte-identical.
fn redo_error(msg: &str) -> FleaError {
    FleaError {
        where_: "redo".into(),
        path: String::new(),
        msg: msg.into(),
    }
}

pub(crate) fn redo_info(shared: &Shared) -> Result<(String, usize), FleaError> {
    let _guard = lock(shared).map_err(|msg| {
        diagnostic(format_args!("{}", msg));
        redo_error("the undo history could not be read")
    })?;
    let newest = load(shared, &mut RebaseMap::unmoved()).and_then(|staged| staged.newest_redo());
    match newest.map_err(|()| redo_error("the undo history could not be read"))? {
        Some(StoredRedo::Ok(replay)) => Ok((replay.op().to_string(), replay.len())),
        Some(StoredRedo::Err(error)) => Err(FleaError {
            where_: "redo".into(),
            path: error.path,
            msg: error.msg,
        }),
        None => Err(redo_error("there is nothing to redo")),
    }
}

#[cfg(test)]
pub(crate) fn claim_redo(shared: &Shared) -> Result<Option<StoredRedo>, ()> {
    claim_redo_with_lists(shared, true).map_err(|_| ())
}

fn claim_redo_with_lists(
    shared: &Shared,
    lists_held: bool,
) -> Result<Option<StoredRedo>, ClaimError> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &mut RebaseMap::unmoved())?;
    let claimed = staged.newest_redo()?;
    if !lists_held
        && matches!(&claimed, Some(StoredRedo::Ok(replay)) if replay.steps().any(list::needs_sweep_lock))
    {
        return Err(ClaimError::Lists);
    }
    if claimed.is_some() {
        staged.drop_newest_redo();
        staged.job_gen = staged.job_gen.wrapping_add(1);
        store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    }
    Ok(claimed)
}

fn commit_redone(
    shared: &Shared,
    raw: Option<(std::fs::Metadata, String)>,
    entry: Entry,
    mut map: RebaseMap,
    failed: bool,
) -> Result<(), ()> {
    #[cfg(test)]
    if let Some((_, text)) = &raw {
        crate::backend::undoprobe::read(text.len());
    }
    if failed {
        map.mark_skip_redo();
    }
    let mut staged = load_text(shared, raw, &mut map)?;
    if failed || map.list_update_failed() {
        for nonce in staged.redo_nonces() {
            map.mark_list_failed(Some(nonce));
        }
    }
    if map.has_changes() {
        list::moved_except(&map);
    }
    if !entry.steps.is_empty() {
        staged.push_gen = staged.push_gen.wrapping_add(1);
        staged.job_gen = staged.job_gen.wrapping_add(1);
        staged.push_undo(&entry, DEPTH);
    }
    if failed || map.list_update_failed() {
        if !failed && map.list_update_failed() {
            diagnostic(format_args!(
                "a pending redo copy list could not be updated, so pending redos were cleared"
            ));
        }
        staged.clear_redo();
    }
    if !trimmed_to_fit(&mut staged) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(())
}

// Mirrors Journal::redo's tail: pre-captures local disk symlinks, live hard-link aliases,
// and 1-FD list metadata strictly outside undosharelock, reusing the caller's ListHold dirfd when present.
#[cfg(test)]
pub(crate) fn finish_redone(
    shared: &Shared,
    entry: Entry,
    changes: &[(ItemIdentity, ItemIdentity)],
    recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
    hardlinks: &[(ItemIdentity, ItemIdentity)],
    failed: bool,
) -> Result<(), ()> {
    finish_redone_with_lists(shared, None, entry, changes, recreated, hardlinks, failed)
}

fn finish_redone_with_lists(
    shared: &Shared,
    lists_dir: Option<Arc<File>>,
    entry: Entry,
    changes: &[(ItemIdentity, ItemIdentity)],
    recreated: &[(CompactPath, ItemIdentity, ItemIdentity)],
    hardlinks: &[(ItemIdentity, ItemIdentity)],
    failed: bool,
) -> Result<(), ()> {
    if recreated.is_empty() {
        let disk = if !changes.is_empty() {
            DiskLinks::with_list_stream(list::scan_known_lists(&shared.dir, lists_dir))
        } else {
            DiskLinks::default()
        };
        #[cfg(test)]
        BEFORE_LOCK.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook(&shared.dir, 0);
            }
        });
        let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
        let raw = read_text(shared, false)?;
        let map = RebaseMap::split_compact_with_links(
            changes.iter().map(|(old, new)| (old, new)),
            std::iter::empty(),
            disk,
        );
        return commit_redone(shared, raw, entry, map, failed);
    }
    let mut capture = Capture::new_shared(&shared.dir, lists_dir);
    let mut unlocked_redo: Option<String> = None;
    let mut unlocked_incomplete = false;
    match read_text(shared, false) {
        Ok(Some((_, text))) => {
            #[cfg(test)]
            crate::backend::undoprobe::capture_read(text.len());
            unlocked_redo = find_redo_slice(&text).map(str::to_owned);
            if let Some(redos) = parse_redo_array(&text) {
                unlocked_incomplete = capture.walk_json_redos(&redos, recreated, hardlinks, true);
            } else {
                capture.probe_recreated_dirs(recreated);
            }
        }
        _ => capture.probe_recreated_dirs(recreated),
    }
    if !changes.is_empty() {
        capture.scan_known_lists();
    }
    let mut attempt = 0usize;
    loop {
        #[cfg(test)]
        BEFORE_LOCK.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook(&shared.dir, attempt);
            }
        });
        let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
        let raw = read_text(shared, false)?;
        if let Some((_, text)) = &raw
            && let Some(cur_redo) = find_redo_slice(text)
            && (unlocked_redo.as_deref() != Some(cur_redo) || unlocked_incomplete)
            && let Some(redos) = parse_redo_array(text)
            && capture.walk_json_redos(&redos, recreated, hardlinks, false)
        {
            if attempt + 1 < MAX_CAPTURE_RETRIES {
                #[cfg(test)]
                crate::backend::undoprobe::capture_read(text.len());
                let next_redo = cur_redo.to_owned();
                drop(_guard);
                unlocked_incomplete = capture.walk_json_redos(&redos, recreated, hardlinks, true);
                if !changes.is_empty() {
                    capture.scan_known_lists();
                }
                unlocked_redo = Some(next_redo);
                attempt += 1;
                continue;
            }
            // Capture retries exhausted under concurrent external appends or persistent list scan failures:
            // preserve the landed undo entry and move-only undo rebasing, clearing unverified pending redos.
            diagnostic(format_args!(
                "the shared undo journal changed during redo capture, so pending redos were cleared"
            ));
            let map = RebaseMap::split_compact_with_links(
                changes.iter().map(|(old, new)| (old, new)),
                std::iter::empty(),
                capture.into_lists_only_disk(),
            );
            return commit_redone(shared, raw, entry, map, true);
        }
        let map = RebaseMap::split_compact_with_links(
            changes.iter().map(|(old, new)| (old, new)),
            recreated.iter().map(|(path, old, new)| (path, old, new)),
            capture.into_disk(),
        );
        return commit_redone(shared, raw, entry, map, failed);
    }
}

pub(crate) fn redo_newest(
    slot: &mut Option<Shared>,
    lists_dir: Option<Arc<File>>,
    id: usize,
    cancel: &std::sync::atomic::AtomicBool,
    tx: &std::sync::mpsc::Sender<crate::backend::opsreq::OpMsg>,
) -> (Result<String, FleaError>, crate::backend::undo::Reached) {
    let Some(shared) = slot.clone() else {
        return (
            Err(redo_error("there is nothing to redo")),
            Default::default(),
        );
    };
    let claimed = match claim_redo_with_lists(&shared, lists_dir.is_some()) {
        Ok(claimed) => claimed,
        Err(ClaimError::Lists) => {
            return (
                Err(redo_error("the undo lists could not be locked; try again")),
                Default::default(),
            );
        }
        Err(ClaimError::History) if shared.contended() => {
            return (
                Err(redo_error("the undo history is busy; try again")),
                Default::default(),
            );
        }
        Err(ClaimError::History) => {
            *slot = None;
            return (
                Err(redo_error("the undo history could not be read")),
                Default::default(),
            );
        }
    };
    let replay = match claimed {
        Some(StoredRedo::Ok(replay)) => replay,
        Some(StoredRedo::Err(error)) => return (Err(error), Default::default()),
        None => {
            return (
                Err(redo_error("there is nothing to redo")),
                Default::default(),
            );
        }
    };
    let Ran {
        mut entry,
        changes,
        recreated,
        hardlinks,
        result,
        left,
        mut records,
    } = replay.run(id, cancel, tx);
    records.persist(Some(&shared.dir), &mut entry.steps);
    let failed = result.is_err();
    let touched = crate::backend::undo::Reached {
        left,
        ..crate::backend::undo::Reached::of(&entry.steps)
    };
    let _ = finish_redone_with_lists(
        &shared, lists_dir, entry, &changes, &recreated, &hardlinks, failed,
    );
    (result, touched)
}
