use super::sshfs::{
    move_one_reporting, prepare_mount, run_with_stop, InFlightGuard, ItemOutcome, SETUP_DEADLINE,
    STALL_DEADLINE,
};
use super::{destdir, locations, Batch};
use crate::backend::collide::{CANCELLED, TRASH_REFUSED};
use crate::backend::{hometrash, trash::Entry};
use std::collections::{hash_map::Entry as Slot, HashMap};
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) type Locations = HashMap<PathBuf, Option<Arc<locations::Location>>>;

// A worker may outlive the transfer's descriptor when a server goes silent.
pub(super) fn pin_parent(path: &Path) -> std::io::Result<Option<File>> {
    if !destdir::is_held(path) {
        return Ok(None);
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_PATH | crate::oflags::O_DIRECTORY)
        .open(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)
        .map(Some)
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
    if let Slot::Vacant(slot) = batch.replace_locations.entry(parent.clone()) {
        let home = hometrash::home_trash_root();
        let dir = parent.clone();
        let Some(setup) = run_with_stop(SETUP_DEADLINE, Some(cancel), move |answered, _| {
            prepare_mount(mount, vec![dir], home, answered)
        }) else {
            return Some(refuse());
        };
        if setup.transport.is_some() {
            return Some(refuse());
        }
        let location = setup
            .location
            .filter(|_| setup.canonical.get(&parent) == Some(&Some(true)));
        slot.insert(location.map(Arc::new));
    }
    let location = batch.replace_locations.get(&parent)?.as_ref()?.clone();
    let Ok(pinned) = pin_parent(original) else {
        return Some(refuse());
    };
    let mut path = original.to_path_buf();
    let outcome = run_with_stop(STALL_DEADLINE, Some(cancel), move |answered, stop| {
        let Some(_guard) = InFlightGuard::try_enter(&shown) else {
            return ItemOutcome::Missing;
        };
        if let Some(dir) = &pinned {
            path = locations::fd_path(dir).join(path.file_name().unwrap_or_default());
        }
        move_one_reporting(
            &location,
            &path,
            &shown,
            &Default::default(),
            &AtomicBool::new(false),
            stop,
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
