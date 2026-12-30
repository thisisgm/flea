//! Calls to a drive that a cancel ends.
use super::pace::STOP_POLL;
use super::{is_sshfs_in, is_stuck, mark_stuck, not_responding, run_paced, Pace, CALL_DEADLINE, STUCK_TTL};
use crate::backend::mountinfo::MountTable;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// An explicit write can be the first request after a server comes back. Only its own
// mount gets a fresh probe, and the regular identity checks still have to pass.
pub(crate) fn probe_write(path: &Path, follow: bool, stop: Option<&dyn Fn() -> bool>) -> Result<(), FleaError> {
    if super::STUCK_COUNT.load(Ordering::Acquire) == 0 {
        return Ok(());
    }
    let Ok(table) = super::mount_table() else { return Ok(()) };
    let (mount, remote) = if follow { table.classify_io(path) } else { table.classify_io_nofollow(path) };
    if remote && is_stuck(&mount, STUCK_TTL) {
        let owned = path.to_path_buf();
        let (slot, left) = wait_for_slot(path, &mount, "write", stop, true)?;
        super::read_remote_until(path, &mount, "write", (stop, left), None, move || {
            let _slot = slot;
            drop(if follow { owned.metadata() } else { owned.symlink_metadata() });
        })?;
    }
    Ok(())
}

// The one worker a drive has for these calls. A cancelled call leaves its syscall running there, and the slot stays taken
// until the drive answers it, so repeated cancels never add a second thread.
struct Slot(PathBuf);

fn taken() -> MutexGuard<'static, HashSet<PathBuf>> {
    static TAKEN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);
    TAKEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Slot {
    fn take(mount: &Path) -> Option<Self> {
        taken().insert(mount.to_path_buf()).then(|| Self(mount.to_path_buf()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        taken().remove(&self.0);
    }
}

// A write retry can bypass a stuck mark, but it still shares the drive's one worker.
fn wait_for_slot(
    path: &Path, mount: &Path, where_: &str, stop: Option<&dyn Fn() -> bool>, probe: bool,
) -> Result<(Slot, Duration), FleaError> {
    let started = Instant::now();
    let slot = loop {
        if stop.is_some_and(|stop| stop()) {
            return Err(crate::backend::opsreq::op_err(where_, &path.exact_text(), "cancelled"));
        }
        if !probe && is_stuck(mount, STUCK_TTL) {
            return Err(not_responding(where_, path, mount));
        }
        if started.elapsed() >= CALL_DEADLINE {
            mark_stuck(mount);
            return Err(not_responding(where_, path, mount));
        }
        if let Some(slot) = Slot::take(mount) {
            break slot;
        }
        std::thread::sleep(STOP_POLL.min(CALL_DEADLINE.saturating_sub(started.elapsed())));
    };
    let left = CALL_DEADLINE.saturating_sub(started.elapsed());
    Ok((slot, left))
}

// call_nofollow_in that a cancel ends too. A local call answers at once, so nothing stops it. The wait for the drive's slot
// counts against the one deadline, and a drive that gave no slot back by then is as silent as one that did not answer.
pub(crate) fn call_nofollow_until<T: Send + 'static>(path: &Path, table: &MountTable, where_: &str, cancel: &AtomicBool, f: impl FnOnce() -> T + Send + 'static) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io_nofollow(path);
    if !remote {
        return run_paced(path, mount, false, false, where_, CALL_DEADLINE, Some(STUCK_TTL), None, None, |_: T| {}, move |_| f(), None);
    }
    let stop = || cancel.load(Ordering::Relaxed);
    let (slot, left) = wait_for_slot(path, &mount, where_, Some(&stop), false)?;
    let look = move |_: &Arc<Pace>| {
        let _slot = slot;
        f()
    };
    run_paced(path, mount, true, false, where_, left, Some(STUCK_TTL), None, Some(&stop), |_: T| {}, look, None)
}

// Counts silence like call_paced_in and also ends on stop; a cancel says nothing about the mount, so it is not marked stuck.
pub(crate) fn call_paced_until<T: Send + 'static>(path: &Path, table: &MountTable, where_: &str, silence: Duration, stop: &dyn Fn() -> bool, f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static) -> Result<T, FleaError> {
    call_paced_until_with_mount(path, table, where_, silence, stop, |_| f)
}

pub(crate) fn call_paced_until_with_mount<T: Send + 'static, F: FnOnce(&Arc<Pace>) -> T + Send + 'static>(path: &Path, table: &MountTable, where_: &str, silence: Duration, stop: &dyn Fn() -> bool, with_mount: impl FnOnce(Option<&Path>) -> F) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io(path);
    let sshfs = remote && is_sshfs_in(path, table);
    let read = with_mount(remote.then_some(mount.as_ref()));
    run_paced(path, mount, remote, sshfs, where_, silence, Some(STUCK_TTL), None, Some(stop), |_: T| {}, read, None)
}

#[cfg(test)]
#[path = "iomount_until_tests.rs"]
mod tests;
