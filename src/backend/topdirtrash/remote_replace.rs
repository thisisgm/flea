use super::sshfs::{
    move_one_reporting, prepare_mount, run_with_stop, InFlightGuard, ItemOutcome, SETUP_DEADLINE,
    STALL_DEADLINE,
};
use super::{destdir, locations, restore_parent::walk_existing_parents, sshfs_restore::RestoreSignals, Batch};
use crate::backend::collide::{CANCELLED, TRASH_REFUSED};
use crate::backend::{hometrash, trash::Entry};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) type Locations = HashMap<PathBuf, Option<Arc<locations::Location>>>;

// The held folder itself and how many folders below it the item is. Those can be swapped for a link, so the caller walks them.
// A worker may outlive the transfer's descriptor when a server goes silent.
pub(super) fn pin_held(path: &Path) -> std::io::Result<Option<(File, usize)>> {
    let Some(rest) = destdir::below_held(path) else {
        return Ok(None);
    };
    let below = rest.components().count().saturating_sub(1);
    OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_PATH | crate::oflags::O_DIRECTORY)
        .open(path.ancestors().nth(below + 1).ok_or(std::io::ErrorKind::InvalidInput)?)
        .map(|dir| Some((dir, below)))
}

// The Trash at this path is still the open one, and a restore would accept it.
fn still_live(location: &locations::Location, answered: &(dyn Fn() + Sync)) -> bool {
    let any = location.root.join("files/any");
    let Ok(Some(live)) = locations::open_for_uri(&location.top, &any, answered) else {
        return false;
    };
    let id = |dir| crate::backend::statx::cached(&locations::fd_path(dir)).map(|at| (at.dev, at.ino));
    [(&live.files, &location.files), (&live.info, &location.info)]
        .into_iter()
        .all(|(now, open)| id(now).is_some_and(|now| id(open) == Some(now)))
}

// The last look before the move: nobody has the reserved name, its record is there, and the Trash is still live.
fn ready(location: &locations::Location, payload: &Path, recorded: &(dyn Fn() -> bool + Sync), answered: &(dyn Fn() + Sync)) -> bool {
    std::thread::scope(|scope| {
        let live = scope.spawn(|| still_live(location, answered));
        let recorded = scope.spawn(recorded);
        let free = payload.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        answered();
        live.join().unwrap_or(false) & recorded.join().unwrap_or(false) && free
    })
}

pub(super) fn rename(
    batch: &mut Batch,
    original: &Path,
    mount: PathBuf,
    cancel: &AtomicBool,
) -> Option<Result<Entry, String>> {
    let refuse = || Err(TRASH_REFUSED.to_string());
    if cancel.load(Ordering::Acquire) {
        return Some(Err(CANCELLED.into()));
    }
    let shown = destdir::spelled(original).into_owned();
    let parent = shown.parent()?.to_path_buf();
    let eligible = batch.canonical.get(&parent).copied();
    if eligible == Some(false) {
        return None;
    }
    let remembered = batch.replace_locations.remove(&mount);
    let home = hometrash::home_trash_root();
    let top = mount.clone();
    let Some(Ok((location, (parent, eligible)))) = run_with_stop(SETUP_DEADLINE, Some(cancel), move |answered, _| {
        let location = match remembered {
            Some(Some(loc)) if still_live(&loc, answered) => Some(loc),
            Some(None) => None,
            _ => {
                let setup = prepare_mount(top, Vec::new(), home, answered);
                if let Some(error) = setup.transport {
                    return Err(error);
                }
                setup.location.map(Arc::new)
            }
        };
        let eligible = match (location.is_some(), eligible) {
            (false, _) => false,
            (true, Some(known)) => known,
            (true, None) => {
                let real = parent.canonicalize();
                answered();
                match real {
                    Ok(real) => real == parent,
                    Err(error) if super::sshfs::is_transport_error(&error) => return Err(error),
                    Err(_) => false,
                }
            }
        };
        Ok((location, (parent, eligible)))
    }) else {
        return Some(refuse());
    };
    batch.canonical.insert(parent, eligible);
    batch.replace_locations.insert(mount, location.clone());
    let location = location.filter(|_| eligible)?;
    let Ok(pinned) = pin_held(original) else {
        return Some(refuse());
    };
    let mut path = original.to_path_buf();
    let outcome = run_with_stop(STALL_DEADLINE, Some(cancel), move |answered, stop| {
        let Some(_guard) = InFlightGuard::try_enter(&shown) else {
            return ItemOutcome::Missing;
        };
        let parent;
        if let Some((dir, below)) = &pinned {
            let mut names: Vec<_> = path.iter().rev().skip(1).take(*below).collect();
            names.reverse();
            let signals = RestoreSignals { answered, cancelled: stop, rename_started: &AtomicBool::new(false) };
            parent = match walk_existing_parents(dir, &names, &signals) {
                Ok((parent, _, reached)) if reached == names.len() => parent,
                _ if stop.load(Ordering::Acquire) => return ItemOutcome::Cancelled,
                _ => return ItemOutcome::Missing,
            };
            path = locations::fd_path(&parent).join(path.file_name().unwrap_or_default());
        }
        move_one_reporting(
            &location,
            &path,
            &shown,
            (&Default::default(), &AtomicBool::new(false)),
            stop,
            Some(&|payload, recorded| ready(&location, payload, recorded, answered)),
            answered,
        )
    });
    match outcome {
        Some(ItemOutcome::Moved(mut entry)) => {
            entry.original = original.to_path_buf();
            Some(Ok(entry))
        }
        Some(ItemOutcome::Fallback) => None,
        Some(ItemOutcome::Cancelled) => Some(Err(CANCELLED.into())),
        Some(ItemOutcome::Missing) => Some(refuse()),
        Some(ItemOutcome::Transport(_)) | None => Some(Err(
            "The Trash stopped answering. The item may have moved.".into(),
        )),
    }
}

#[cfg(test)]
#[path = "remote_replace_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "held_parent_tests.rs"]
mod held_parent_tests;
