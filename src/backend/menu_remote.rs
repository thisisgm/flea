// Bounds remote menu worker calls by silence (CALL_DEADLINE) with immediate cancellation wakeups.
use super::{Snapshot, MENU_STOPPED};
use crate::backend::iomount::{self, CALL_DEADLINE};
use crate::backend::menu_registry::Registry;
use crate::backend::mountinfo::{self, MountTable};
use crate::backend::netfs;
use crate::backend::trashmanifest::Cancellation;
use crate::backend::walkmounts;
use crate::json::{field_str, field_usize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const CANCEL_POLL: Duration = Duration::from_millis(20);

pub(in crate::backend) type MountSnap = (Arc<MountTable>, Arc<str>);

// Wakes any waiting remote menu supervisor immediately when a newer snapshot or close cancels it.
#[derive(Clone, Default)]
pub(in crate::backend) struct CancelWake(Arc<(Mutex<u64>, Condvar)>);

impl CancelWake {
    pub(super) fn notify(&self) {
        let mut seq = self.0 .0.lock().unwrap_or_else(|e| e.into_inner());
        *seq = seq.wrapping_add(1);
        self.0 .1.notify_all();
    }
}

pub(in crate::backend) enum Outcome<T> {
    Done(T),
    Cancelled,
    TimedOut(PathBuf),
    Stuck(PathBuf),
    Stopped,
}

enum Clock {
    Real(Instant),
    #[cfg(test)]
    Virtual(Arc<AtomicU64>),
}

impl Clock {
    fn for_mounts(mounts: &[PathBuf]) -> Self {
        #[cfg(test)]
        if let Some(ms) = test_seams::clock(mounts) {
            return Self::Virtual(ms);
        }
        let _ = mounts;
        Self::Real(Instant::now())
    }

    fn now(&self) -> Duration {
        match self {
            Self::Real(origin) => origin.elapsed(),
            #[cfg(test)]
            Self::Virtual(ms) => Duration::from_millis(ms.load(Ordering::SeqCst)),
        }
    }
}

pub(in crate::backend) fn not_responding(mount: &Path) -> String {
    format!("{} is not responding.", mount.display())
}

pub(in crate::backend) fn stopped_error() -> String {
    MENU_STOPPED.into()
}

pub(super) fn capture_mounts() -> Option<MountSnap> {
    iomount::mount_snapshot()
        .ok()
        .map(|snap| (Arc::clone(&snap.table), Arc::clone(&snap.body)))
}

// Remote mounts this menu operation may touch; empty means local and stays inline with no hop.
pub(super) fn mounts_for(
    op: &str,
    line: &str,
    paths: &[String],
    cursor: Option<&str>,
    state: &Snapshot,
    snap: Option<&MountSnap>,
) -> Vec<PathBuf> {
    let owned;
    let (table, body) = match snap {
        Some((table, body)) => (table, body.as_ref()),
        None => match capture_mounts() {
            Some(captured) => {
                owned = captured;
                (&owned.0, owned.1.as_ref())
            }
            None => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    let mut mounts = mountinfo::ByParent::new(Arc::clone(table));
    if op == "snapshot" {
        if field_usize(line, "id").unwrap_or(0) == 0 || paths.is_empty() {
            return out;
        }
        for path in paths {
            add_cached_nofollow(&flea::bytename::view(path), &mut mounts, &mut out);
        }
        if let Some(cursor) = cursor {
            add_cached_nofollow(&flea::bytename::view(cursor), &mut mounts, &mut out);
        }
        return out;
    }
    if op == "close"
        || state.id == 0
        || field_usize(line, "id") != Some(state.id)
        || state.items.is_empty()
    {
        return out;
    }
    let follow_links = matches!(op, "applications" | "openWith");
    let check_submounts = matches!(
        op,
        "prepareDelete" | "refreshDelete" | "checkDelete"
    );
    let remote_points = if check_submounts {
        mountinfo::mounts_in(body)
            .into_iter()
            .filter(|(_, fs)| netfs::can_wedge(fs))
            .map(|(mount, _)| mount)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    for item in &state.items {
        let (mount, remote) = if item.is_symlink() {
            mounts.classify(&item.path)
        } else {
            mounts.classify_nofollow(&item.path)
        };
        if remote && !out.iter().any(|known| known.as_path() == mount.as_path()) {
            out.push(mount);
        }
        if follow_links
            && item.is_symlink()
            && !remote
            && let Ok(target) = std::fs::read_link(&item.path)
        {
            let resolved = if target.is_absolute() {
                target
            } else {
                item.path
                    .parent()
                    .map_or(target.clone(), |parent| parent.join(&target))
            };
            add_cached(&resolved, &mut mounts, &mut out);
        }
        if !remote_points.is_empty() && (item.is_dir() || op == "refreshDelete") {
            for mount in &remote_points {
                if mount.starts_with(&item.path) && !out.contains(mount) {
                    out.push(mount.clone());
                }
            }
        }
    }
    if op == "providerDestination" {
        if let Some(dest) = field_str(line, "dest") {
            add_cached(&flea::bytename::view(&dest), &mut mounts, &mut out);
        }
    } else if matches!(op, "validate" | "activate") {
        if let Some(cursor) = &state.cursor {
            add_cached(&cursor.path, &mut mounts, &mut out);
        }
        if let Some(dest) = &state.provider_destination {
            add_cached(&dest.path, &mut mounts, &mut out);
        }
        if matches!(
            field_str(line, "action").as_deref(),
            Some("dropbox" | "sharelink")
        ) && let Some(dest) = field_str(line, "dest")
        {
            add_cached(&flea::bytename::view(&dest), &mut mounts, &mut out);
        }
    }
    out
}

pub(in crate::backend) fn mounts_for_path(path: &Path, snap: Option<&MountSnap>) -> Vec<PathBuf> {
    let owned;
    let table = match snap {
        Some((table, _)) => table.as_ref(),
        None => match capture_mounts() {
            Some(captured) => {
                owned = captured;
                owned.0.as_ref()
            }
            None => return Vec::new(),
        },
    };
    let mut out = Vec::new();
    add_path(path, table, &mut out);
    out
}

fn add_path(path: &Path, table: &MountTable, out: &mut Vec<PathBuf>) {
    let (mount, remote) = table.classify_io(path);
    if remote && !out.iter().any(|known| known.as_path() == mount.as_ref()) {
        out.push(mount.into_owned());
    }
}

fn add_cached(path: &Path, mounts: &mut mountinfo::ByParent, out: &mut Vec<PathBuf>) {
    let (mount, remote) = mounts.classify(path);
    if remote && !out.iter().any(|known| known.as_path() == mount.as_path()) {
        out.push(mount);
    }
}

fn add_cached_nofollow(path: &Path, mounts: &mut mountinfo::ByParent, out: &mut Vec<PathBuf>) {
    let (mount, remote) = mounts.classify_nofollow(path);
    if remote && !out.iter().any(|known| known.as_path() == mount.as_path()) {
        out.push(mount);
    }
}

// One silence bound for every remote menu call; any answered syscall or gio output resets it.
pub(in crate::backend) fn silence_limit(mounts: &[PathBuf]) -> Duration {
    #[cfg(test)]
    if let Some(bound) = test_seams::deadline(mounts) {
        return bound;
    }
    let _ = mounts;
    CALL_DEADLINE
}

// Cancels an abandoned remote gio child off the menu worker so reap contention cannot stall it.
pub(super) fn cancel_registry(registry: Registry) {
    std::thread::spawn(move || {
        let _ = registry.cancel();
    });
}

struct MountWatch {
    mount: PathBuf,
    silent_since: Duration,
    probe: Option<limits::ProbeHandle>,
}

pub(in crate::backend) fn run<T: Send + 'static>(
    mounts: &[PathBuf],
    limit: Duration,
    cancel: &Cancellation,
    wake: &CancelWake,
    on_abort: impl FnOnce(),
    work: impl FnOnce(Cancellation) -> T + Send + 'static,
) -> Outcome<T> {
    if cancel.check().is_err() {
        return Outcome::Cancelled;
    }
    if let Some(mount) = walkmounts::stuck_among(mounts) {
        return Outcome::Stuck(mount);
    }
    let permit = match limits::acquire_worker(mounts) {
        Ok(permit) => permit,
        Err(mount) => return Outcome::Stuck(mount),
    };
    let stop_flag = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(AtomicU64::new(0));
    let worker_cancel = cancel.with_remote(Arc::clone(&stop_flag), Arc::clone(&progress));
    let done: Arc<Mutex<Option<Result<T, ()>>>> = Arc::new(Mutex::new(None));
    let clock = Clock::for_mounts(mounts);
    let start = clock.now();
    let worker_done = Arc::clone(&done);
    let worker_wake = wake.clone();
    std::thread::spawn(move || {
        let _permit = permit;
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || work(worker_cancel)))
                .map_err(|_| ());
        *worker_done.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        worker_wake.notify();
    });
    let mut seen = 0u64;
    let mut watches: Vec<MountWatch> = mounts
        .iter()
        .cloned()
        .map(|mount| MountWatch {
            mount,
            silent_since: start,
            probe: None,
        })
        .collect();
    let mut seq = wake.0 .0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(result) = done.lock().unwrap_or_else(|e| e.into_inner()).take() {
            drop(seq);
            return match result {
                Ok(value) => {
                    if cancel.check().is_err() {
                        Outcome::Cancelled
                    } else {
                        for mount in mounts {
                            iomount::clear_stuck(mount);
                        }
                        Outcome::Done(value)
                    }
                }
                Err(()) => Outcome::Stopped,
            };
        }
        if cancel.check().is_err() {
            drop(seq);
            stop_flag.store(true, Ordering::Release);
            on_abort();
            return Outcome::Cancelled;
        }
        let now = clock.now();
        let current = progress.load(Ordering::Relaxed);
        if current != seen {
            seen = current;
            for watch in &mut watches {
                watch.silent_since = now;
                watch.probe = None;
            }
            #[cfg(test)]
            test_seams::note_observed(mounts, seen);
        }
        // Harvest answered per-mount probes first and start independent probes per silent mount.
        for watch in &mut watches {
            if watch
                .probe
                .as_ref()
                .is_some_and(limits::ProbeHandle::is_answered)
            {
                watch.probe = None;
                watch.silent_since = now;
                #[cfg(test)]
                test_seams::note_answered_mount(&watch.mount);
            }
            let elapsed = now.saturating_sub(watch.silent_since);
            if watch.probe.is_none() && elapsed >= limit / 2 {
                watch.probe = Some(limits::ask_mount(&watch.mount, wake));
            }
        }
        let mut max_elapsed = Duration::ZERO;
        for watch in &watches {
            let elapsed = now.saturating_sub(watch.silent_since);
            if elapsed >= limit {
                drop(seq);
                stop_flag.store(true, Ordering::Release);
                on_abort();
                iomount::mark_stuck(&watch.mount);
                return Outcome::TimedOut(watch.mount.clone());
            }
            max_elapsed = max_elapsed.max(elapsed);
        }
        let wait = limit.saturating_sub(max_elapsed).min(CANCEL_POLL);
        let (guard, _) = wake
            .0
             .1
            .wait_timeout(seq, wait)
            .unwrap_or_else(|e| e.into_inner());
        seq = guard;
    }
}

#[path = "menu_remote_limits.rs"]
mod limits;

pub(in crate::backend) use limits::acquire_worker;
#[cfg(test)]
pub(in crate::backend) use limits::{active_counts, MAX_WORKERS_PER_MOUNT};

#[cfg(test)]
#[path = "menu_remote_seams.rs"]
pub(in crate::backend) mod test_seams;

#[cfg(test)]
#[path = "menu_remote_progress_tests.rs"]
mod progress_tests;

#[cfg(test)]
#[path = "menu_remote_tests.rs"]
mod tests;
