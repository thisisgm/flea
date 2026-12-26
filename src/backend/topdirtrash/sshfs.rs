// Bounded concurrent topdir Trash moves for writable sshfs and kernel NFS mounts.
use super::{locations, records, restore_record::read_record, Batch};
#[path = "sshfs_workers.rs"]
mod workers;
use crate::backend::hometrash::{home_trash_root, random_number, reserve};
use crate::backend::opsreq::destdir;
use crate::backend::trash::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) use super::sshfs_bound::{run_bounded, run_bounded_cancellable, run_with_stop};

pub(crate) type LatePublish = Arc<dyn Fn(Vec<Entry>) + Send + Sync>;

pub(super) const SSHFS_WORKERS: usize = 8;
// Matches iomount::CALL_DEADLINE; every answered setup reply starts it again, so only a silent server ends setup.
pub(super) const SETUP_DEADLINE: Duration = Duration::from_secs(5);
// Matches TRASH_TIMEOUT: reset on every completed item, so a live batch finishes and a dead server stops.
pub(super) const STALL_DEADLINE: Duration = Duration::from_secs(10);
pub(super) const DRAIN_DEADLINE: Duration = Duration::from_secs(2);

pub(super) use workers::{InFlightGuard, is_in_flight};

pub(crate) struct SshfsResult {
    pub entries: Vec<(usize, Entry)>,
    pub missing: usize,
    pub fallback: Vec<usize>,
    pub stopped_failed: usize,
    pub stop_reason: Option<String>,
}

pub(super) enum ItemOutcome {
    Moved(Entry),
    Missing,
    Fallback,
    Cancelled,
    Transport(std::io::Error),
}

// Network/FUSE disconnect errors mean the server is gone; stopping avoids falling back to gio on a dead mount.
pub(crate) fn is_transport_error(error: &std::io::Error) -> bool {
    const EIO: i32 = 5;
    const EPIPE: i32 = 32;
    const ENETDOWN: i32 = 100;
    const ENETUNREACH: i32 = 101;
    const ENETRESET: i32 = 102;
    const ECONNABORTED: i32 = 103;
    const ECONNRESET: i32 = 104;
    const ENOTCONN: i32 = 107;
    const ESHUTDOWN: i32 = 108;
    const ETIMEDOUT: i32 = 110;
    const EHOSTUNREACH: i32 = 113;
    const ESTALE: i32 = 116;
    matches!(
        error.raw_os_error(),
        Some(
            EIO | EPIPE
                | ENETDOWN
                | ENETUNREACH
                | ENETRESET
                | ECONNABORTED
                | ECONNRESET
                | ENOTCONN
                | ESHUTDOWN
                | ETIMEDOUT
                | EHOSTUNREACH
                | ESTALE
        )
    )
}

pub(super) fn transport_message(error: &std::io::Error, unknown_in_flight: bool) -> String {
    let base = if error.raw_os_error() == Some(110) {
        "The Trash took too long to answer".to_string()
    } else {
        crate::error::from_io("trash", "", error).msg
    };
    if unknown_in_flight {
        format!("{base}; whether the remaining items moved is unknown")
    } else {
        base
    }
}

pub(super) struct MountSetup {
    pub(super) location: Option<locations::Location>,
    pub(super) canonical: HashMap<PathBuf, Option<bool>>,
    pub(super) transport: Option<std::io::Error>,
}

pub(super) fn prepare_mount(
    top: PathBuf,
    parents: Vec<PathBuf>,
    home: Option<PathBuf>,
    answered: &(dyn Fn() + Sync),
) -> MountSetup {
    let home_dev = home
        .and_then(|root| root.ancestors().find_map(|at| at.metadata().ok()))
        .map(|meta| meta.dev());
    // A home Trash on this same device is refused before any folder is made there.
    let location = match locations::at_checked_reporting::<true>(&top, true, home_dev, answered) {
        Ok(locs) => locs.into_iter().next(),
        Err(error) if is_transport_error(&error) => {
            return MountSetup {
                location: None,
                canonical: HashMap::new(),
                transport: Some(error),
            };
        }
        Err(_) => None,
    };
    let mut canonical = HashMap::new();
    if location.is_some() {
        for parent in parents {
            let outcome = parent.canonicalize();
            answered();
            match outcome {
                Ok(real) => {
                    let same = real == parent;
                    canonical.insert(parent, Some(same));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    canonical.insert(parent, None);
                }
                Err(error) if is_transport_error(&error) => {
                    return MountSetup {
                        location: None,
                        canonical,
                        transport: Some(error),
                    };
                }
                Err(_) => {
                    canonical.insert(parent, Some(false));
                }
            }
        }
    }
    MountSetup {
        location,
        canonical,
        transport: None,
    }
}

pub(super) fn move_one(
    location: &locations::Location,
    original: &Path,
    refused_parents: &Mutex<HashSet<PathBuf>>,
    mount_refused: &AtomicBool,
    stop: &AtomicBool,
) -> ItemOutcome {
    let refused = (refused_parents, mount_refused);
    move_one_reporting(location, original, &destdir::spelled(original), refused, stop, None, &|| {})
}

type LastLook<'a> = &'a dyn Fn(&Path, &(dyn Fn() -> bool + Sync)) -> bool;
pub(super) fn move_one_reporting(
    location: &locations::Location,
    original: &Path,
    shown: &Path,
    (refused_parents, mount_refused): (&Mutex<HashSet<PathBuf>>, &AtomicBool),
    stop: &AtomicBool,
    last_look: Option<LastLook>,
    answered: &(dyn Fn() + Sync),
) -> ItemOutcome {
    if stop.load(Ordering::Acquire) {
        return ItemOutcome::Cancelled;
    }
    if mount_refused.load(Ordering::Acquire) {
        return ItemOutcome::Fallback;
    }
    let Some(name) = original.file_name() else {
        return ItemOutcome::Fallback;
    };
    let parent = original.parent().map(Path::to_path_buf);
    if let Some(dir) = &parent
        && refused_parents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(dir)
    {
        return ItemOutcome::Fallback;
    }
    let original_meta = original.symlink_metadata();
    answered();
    match original_meta {
        Ok(meta) => {
            if meta.dev() != location.dev {
                return ItemOutcome::Fallback;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ItemOutcome::Missing;
        }
        Err(error) if is_transport_error(&error) => {
            return ItemOutcome::Transport(error);
        }
        Err(_) => return ItemOutcome::Fallback,
    }
    if stop.load(Ordering::Acquire) {
        return ItemOutcome::Cancelled;
    }
    let Ok(relative) = shown.strip_prefix(&location.top) else {
        return ItemOutcome::Fallback;
    };
    let files = locations::fd_path(&location.files);
    let info = locations::fd_path(&location.info);
    // Synced, since a full or over-quota server refuses the bytes only when they are flushed, and the item must not move without its record.
    let reserved = reserve(None, &info, relative, name, random_number().max(2), true, answered);
    answered();
    let (candidate, info_path) = match reserved {
        Ok(pair) => pair,
        Err(error) if is_transport_error(&error) => return ItemOutcome::Transport(error),
        Err(error) => {
            if error.raw_os_error() == Some(libc::EROFS) {
                mount_refused.store(true, Ordering::Release);
            }
            return ItemOutcome::Fallback;
        }
    };
    #[cfg(test)]
    run_before_rename(shown);
    let payload = files.join(&candidate);
    // Another program can move the record away and save its own file there. Only a record that names this item is ours.
    let ours = || read_record(&info_path, &location.root, answered).is_ok_and(|(_, _, named)| named == shown);
    let clean = || {
        if ours() {
            let _ = std::fs::remove_file(&info_path);
        }
    };
    let ready = last_look.is_none_or(|look| look(&payload, &ours));
    let stopped = stop.load(Ordering::Acquire);
    if stopped || !ready {
        clean();
        return if stopped { ItemOutcome::Cancelled } else { ItemOutcome::Fallback };
    }
    #[cfg(test)]
    if REPLAY_RENAME.with(|slot| slot.replace(false)) {
        std::fs::rename(original, &payload).unwrap();
    }
    #[cfg(test)]
    let forced = locations::forced_error(original);
    #[cfg(not(test))]
    let forced = None;
    let renamed = forced.map_or_else(|| std::fs::rename(original, &payload), Err);
    answered();
    let failed = renamed.err().and_then(|error| {
        let landed = payload.symlink_metadata();
        answered();
        match landed {
            Ok(_) => None,
            Err(look) if look.kind() == std::io::ErrorKind::NotFound => Some(Ok(error)),
            Err(look) => Some(Err(look)),
        }
    });
    if let Some(failed) = failed {
        // The server may still finish a move whose answer was lost, so its record stays.
        let error = match failed {
            Ok(error) if !is_transport_error(&error) => error,
            Ok(error) | Err(error) => return ItemOutcome::Transport(error),
        };
        let gone = error.kind() == std::io::ErrorKind::NotFound && original.symlink_metadata().is_err();
        // NFSv4 can answer the look above from the last look's "not there", although a repeated move had already landed.
        if gone && last_look.is_some() {
            return ItemOutcome::Transport(error);
        }
        clean();
        if gone {
            return ItemOutcome::Missing;
        }
        if error.raw_os_error() == Some(libc::EROFS) {
            mount_refused.store(true, Ordering::Release);
        }
        // Only EACCES marks the folder unwritable; EPERM in a sticky shared folder affects only another user's item.
        if error.raw_os_error() == Some(libc::EACCES)
            && let Some(dir) = parent
        {
            refused_parents
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(dir);
        }
        return ItemOutcome::Fallback;
    }
    let uri = records::uri(&location.root.join("files").join(&candidate));
    ItemOutcome::Moved(Entry {
        original: original.to_path_buf(),
        uri,
        before: Vec::new(),
        trashed_at: String::new(),
        folder: None,
    })
}

pub(crate) fn trash_sshfs_with_late(
    batch: &mut Batch,
    paths: &[PathBuf],
    indices: &[usize],
    on_late: Option<LatePublish>,
) -> SshfsResult {
    let mut result = SshfsResult {
        entries: Vec::new(),
        missing: 0,
        fallback: Vec::new(),
        stopped_failed: 0,
        stop_reason: None,
    };
    let mut by_mount: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    for &idx in indices {
        if let Some(mount) = batch.remote_trash_mount(&paths[idx]) {
            by_mount.entry(mount).or_default().push(idx);
        } else {
            result.fallback.push(idx);
        }
    }
    for (top, mount_indices) in by_mount {
        let mut parents: Vec<PathBuf> = mount_indices
            .iter()
            .filter_map(|&i| destdir::spelled(&paths[i]).parent().map(Path::to_path_buf))
            .collect();
        parents.sort();
        parents.dedup();
        let home = home_trash_root();
        let setup = run_bounded(SETUP_DEADLINE, move |answered| {
            prepare_mount(top, parents, home, answered)
        });
        let Some(setup) = setup else {
            result.stopped_failed += mount_indices.len();
            result
                .stop_reason
                .get_or_insert_with(|| "The Trash took too long to answer".to_string());
            continue;
        };
        if let Some(error) = setup.transport {
            result.stopped_failed += mount_indices.len();
            result
                .stop_reason
                .get_or_insert_with(|| transport_message(&error, false));
            continue;
        }
        let Some(location) = setup.location else {
            result.fallback.extend(mount_indices);
            continue;
        };
        let mut work = Vec::new();
        for idx in mount_indices {
            if is_in_flight(&paths[idx]) {
                result.stopped_failed += 1;
                result
                    .stop_reason
                    .get_or_insert_with(|| "those items are still moving to the Trash".to_string());
                continue;
            }
            let parent = destdir::spelled(&paths[idx])
                .parent()
                .map(Path::to_path_buf);
            match parent.and_then(|p| setup.canonical.get(&p).copied()) {
                Some(Some(true)) => work.push((idx, paths[idx].clone())),
                Some(None) => result.missing += 1,
                _ => result.fallback.push(idx),
            }
        }
        if work.is_empty() {
            continue;
        }
        workers::run_mount_workers(location, work, on_late.clone(), &mut result);
    }
    result
}

// Runs once between the record and the last look; shared, since that step runs on worker threads, and keyed by each test's own item.
#[cfg(test)]
type BeforeRename = (PathBuf, Box<dyn FnOnce() + Send>);
#[cfg(test)]
static BEFORE_RENAME: Mutex<Vec<BeforeRename>> = Mutex::new(Vec::new());
#[cfg(test)]
pub(super) fn test_before_rename(item: &Path, hook: impl FnOnce() + Send + 'static) {
    BEFORE_RENAME.lock().unwrap_or_else(|e| e.into_inner()).push((item.to_path_buf(), Box::new(hook)));
}
#[cfg(test)]
fn run_before_rename(item: &Path) {
    let mut hooks = BEFORE_RENAME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(at) = hooks.iter().position(|(at, _)| at == item) else { return };
    let (_, hook) = hooks.remove(at);
    drop(hooks);
    hook();
}

#[cfg(test)]
thread_local! {
    pub(super) static REPLAY_RENAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
#[path = "sshfs_reserve_tests.rs"]
mod reserve_tests;
