// Path syscalls leave the loop for mount-keyed workers; see AGENTS.md "Mount workers".
use crate::backend::mountinfo::MountTable;
use crate::error::FleaError;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
// One deadline for a single path call, well past a cold listing and under every rail bound.
pub(crate) const CALL_DEADLINE: Duration = Duration::from_secs(5);
// One deadline for a bulk pass, matching gio and mount rather than a single stat.
pub(crate) const BULK_DEADLINE: Duration = Duration::from_secs(15);
// A stuck mount answers at once until this passes, then the next request probes it again.
pub(crate) const STUCK_TTL: Duration = Duration::from_secs(30);
static STUCK_COUNT: AtomicUsize = AtomicUsize::new(0);
fn stuck_table() -> &'static Mutex<HashMap<PathBuf, Instant>> {
    static STUCK: LazyLock<Mutex<HashMap<PathBuf, Instant>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    &STUCK
}
// A mount marked stuck inside its TTL answers at once without a worker.
pub(crate) fn is_stuck(mount: &Path, ttl: Duration) -> bool {
    #[cfg(test)]
    if TEST_STUCK.with(|slot| slot.borrow().as_deref() == Some(mount)) {
        return true;
    }
    if STUCK_COUNT.load(Ordering::Acquire) == 0 {
        return false;
    }
    stuck_table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(mount)
        .is_some_and(|marked| marked.elapsed() < ttl)
}
// A call past its deadline marks its mount, so later requests on it answer at once.
pub(super) fn mark_stuck(mount: &Path) {
    let mut table = stuck_table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    table.insert(mount.to_path_buf(), Instant::now());
    STUCK_COUNT.store(table.len(), Ordering::Release);
}
// A call that answered clears its mount, so the next request probes it again.
pub(super) fn clear_stuck(mount: &Path) {
    if STUCK_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut table = stuck_table()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    table.remove(mount);
    STUCK_COUNT.store(table.len(), Ordering::Release);
}
// Sample body: "1 0 8:1 / / rw - ext4 /dev/a rw" keys /foo to / without touching the mounted filesystem.
pub fn mount_key(path: &Path, body: &str) -> PathBuf {
    if let Some(table) = cached_table_for(body) {
        return table.mount_key(path).into_owned();
    }
    if let Some(root) = super::extclass::gvfs_root(path) {
        return root;
    }
    let resolved = super::mountinfo::resolve_in(path, body);
    super::extclass::gvfs_root(&resolved)
        .or_else(|| super::mountinfo::mount_entry_raw(&resolved, body).map(|e| e.mount))
        .unwrap_or_else(|| PathBuf::from("/"))
}
#[cfg(test)]
pub(crate) use mount_cache::with_mountinfo_failure;
pub(crate) use mount_cache::{
    cached_table_for, mount_snapshot, mount_table, mountinfo, MountSnapshot,
};
#[path = "iomount_cache.rs"]
mod mount_cache;
// A mount whose syscalls can wedge: gvfs, network fstypes and any FUSE daemon.
pub fn is_remote(path: &Path, body: &str) -> bool {
    if let Some(table) = cached_table_for(body) {
        return table.is_remote(path);
    }
    if super::extclass::gvfs_class(path).is_some() {
        return true;
    }
    let resolved = super::mountinfo::resolve_in(path, body);
    super::extclass::gvfs_class(&resolved).is_some()
        || super::mountinfo::mount_entry_raw(&resolved, body).is_some_and(|e| super::netfs::can_wedge(&e.fstype))
}
pub(crate) fn is_remote_in(path: &Path, table: &MountTable) -> bool { table.is_remote(path) }
pub(crate) fn mount_key_in(path: &Path, table: &MountTable) -> PathBuf { table.mount_key(path).into_owned() }
pub(crate) fn mount_key_plain_in(path: &Path, table: &MountTable) -> PathBuf { table.mount_key_plain(path).to_path_buf() }
fn classify_body(path: &Path, body: &str) -> (PathBuf, bool) {
    if let Some(table) = cached_table_for(body) {
        let (mount, remote) = table.classify_io(path);
        return (mount.into_owned(), remote);
    }
    classify_resolved_in_body(path, body, super::mountinfo::resolve_in)
}
fn classify_body_nofollow(path: &Path, body: &str) -> (PathBuf, bool) {
    if let Some(table) = cached_table_for(body) {
        let (mount, remote) = table.classify_io_nofollow(path);
        return (mount.into_owned(), remote);
    }
    classify_resolved_in_body(path, body, super::mountinfo::resolve_nofollow_in)
}

fn classify_resolved_in_body<'a>(
    path: &'a Path,
    body: &str,
    resolve: impl FnOnce(&'a Path, &str) -> Cow<'a, Path>,
) -> (PathBuf, bool) {
    if let Some(root) = super::extclass::gvfs_root(path) {
        return (root, true);
    }
    let resolved = resolve(path, body);
    if let Some(root) = super::extclass::gvfs_root(&resolved) {
        return (root, true);
    }
    let gvfs = super::extclass::gvfs_class(&resolved).is_some();
    match super::mountinfo::mount_entry_raw(&resolved, body) {
        Some(e) => (e.mount, gvfs || super::netfs::can_wedge(&e.fstype)),
        None => (PathBuf::from("/"), gvfs),
    }
}

pub(crate) fn mount_key_nofollow(path: &Path, body: &str) -> PathBuf {
    classify_body_nofollow(path, body).0
}
// One plain sentence naming the mount: "<mount> is not responding."
pub(crate) fn not_responding(where_: &str, path: &Path, mount: &Path) -> FleaError {
    FleaError {
        where_: where_.to_string(),
        path: path.to_string_lossy().to_string(),
        msg: format!("{} is not responding.", mount.display()),
    }
}
// Single-path bound: CALL_DEADLINE on a worker, then stuck for STUCK_TTL.
pub fn call<T: Send + 'static>(
    path: &Path,
    body: &str,
    where_: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    call_with(path, body, where_, CALL_DEADLINE, STUCK_TTL, f)
}
// Non-following bound for lstat/rename on a link itself: resolves parent links only.
pub fn call_nofollow<T: Send + 'static>(
    path: &Path,
    body: &str,
    where_: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    if let Some(table) = cached_table_for(body) {
        let (mount, remote) = table.classify_io_nofollow(path);
        return run_bounded(path, mount, remote, where_, CALL_DEADLINE, STUCK_TTL, |_: T| {}, f);
    }
    let (mount, remote) = classify_body_nofollow(path, body);
    run_bounded(path, Cow::Owned(mount), remote, where_, CALL_DEADLINE, STUCK_TTL, |_: T| {}, f)
}
pub(crate) fn call_in<T: Send + 'static>(path: &Path, table: &MountTable, where_: &str, f: impl FnOnce() -> T + Send + 'static) -> Result<T, FleaError> {
    call_with_flag_in(path, table, where_, CALL_DEADLINE, STUCK_TTL, |_: T| {}, f)
}
pub(crate) fn call_nofollow_in<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    where_: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io_nofollow(path);
    run_bounded(path, mount, remote, where_, CALL_DEADLINE, STUCK_TTL, |_: T| {}, f)
}
// call_nofollow_in that a cancel ends too. A local call answers at once, so nothing stops it.
pub(crate) fn call_nofollow_until<T: Send + 'static>(path: &Path, table: &MountTable, where_: &str, cancel: &AtomicBool, f: impl FnOnce() -> T + Send + 'static) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io_nofollow(path);
    let stop = || cancel.load(Ordering::Relaxed);
    run_paced(path, mount, remote, false, where_, CALL_DEADLINE, Some(STUCK_TTL), None, remote.then_some(&stop as &dyn Fn() -> bool), |_: T| {}, move |_| f(), None)
}
pub(crate) fn call_classified<T: Send + 'static>(path: &Path, mount: Cow<'_, Path>, remote: bool, where_: &str, f: impl FnOnce() -> T + Send + 'static) -> Result<T, FleaError> {
    run_bounded(path, mount, remote, where_, CALL_DEADLINE, STUCK_TTL, |_: T| {}, f)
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
// A read that probes even after a stuck mark. It ends at the caller's silence limit, and at its stop before that.
pub(super) fn read_remote_until<T: Send + 'static>(path: &Path, mount: &Path, where_: &str, (stop, silence): (Option<&dyn Fn() -> bool>, Duration), launch: Option<ReadLaunch<'_>>, read: impl FnOnce() -> T + Send + 'static) -> Result<T, FleaError> {
    run_paced(path, Cow::Borrowed(mount), true, false, where_, silence, Some(Duration::ZERO), None, stop, |_: T| {}, move |_| read(), launch)
}
// A worker that died before answering is this machine's fault, never the mount's.
pub(crate) fn internal_failure(where_: &str, path: &Path) -> FleaError {
    FleaError {
        where_: where_.to_string(),
        path: path.to_string_lossy().to_string(),
        msg: "the operation stopped without answering.".to_string(),
    }
}
// A remote call runs on a worker with a deadline; a local call runs inline with no hop.
pub(super) fn call_with<T: Send + 'static>(
    path: &Path,
    body: &str,
    where_: &str,
    deadline: Duration,
    ttl: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    call_with_flag(path, body, where_, deadline, ttl, |_: T| {}, f)
}
// A late value goes back here instead of the floor; the list worker hands its watch to the loop through it.
fn call_with_flag<T: Send + 'static>(
    path: &Path,
    body: &str,
    where_: &str,
    deadline: Duration,
    ttl: Duration,
    late: impl FnOnce(T) + Send + 'static,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    if let Some(table) = cached_table_for(body) {
        return call_with_flag_in(path, &table, where_, deadline, ttl, late, f);
    }
    let (mount, remote) = classify_body(path, body);
    run_bounded(
        path,
        Cow::Owned(mount),
        remote,
        where_,
        deadline,
        ttl,
        late,
        f,
    )
}
pub(super) fn call_with_flag_in<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    where_: &str,
    deadline: Duration,
    ttl: Duration,
    late: impl FnOnce(T) + Send + 'static,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io(path);
    run_bounded(path, mount, remote, where_, deadline, ttl, late, f)
}
// The mount table every write decision reads; tests map a sandbox onto a fake mount through it.
pub fn mount_body() -> String {
    #[cfg(test)]
    if let Some(snap) = TEST_BODY.with(|slot| slot.borrow().clone()) {
        return snap.body.to_string();
    }
    flea::mount_table::read().unwrap_or_default()
}
// A remote write either answers in time or stays running past the deadline; the loop moves on and the worker reports late.
#[cfg(test)]
pub enum SlowWrite<T> {
    Ready(Result<T, FleaError>),
    Slow {
        mount: PathBuf,
        rx: std::sync::mpsc::Receiver<Result<T, FleaError>>,
    },
}
// One whole sentence per operation, each with {mount} for the slow mount.
pub const SLOW_RENAME: &str = "{mount} is slow. The rename will finish on its own.";
pub const SLOW_MKDIR: &str = "{mount} is slow. The new folder will finish on its own.";
pub const SLOW_NEW_FILE: &str = "{mount} is slow. The new file will finish on its own.";
pub const SLOW_PERMISSIONS: &str = "{mount} is slow. The permission change will finish on its own.";
pub const SLOW_BULK_RENAME: &str = "{mount} is slow. The bulk rename will finish on its own.";
pub const SLOW_TAGS: &str = "{mount} is slow. The tag change will finish on its own.";
// The remote mount root holding path, or None when path is local (cached, respects TEST_BODY).
pub(crate) fn remote_mount(path: &Path) -> Option<PathBuf> {
    if let Ok(table) = mount_table() {
        let (mount, remote) = table.classify_io(path);
        return remote.then(|| mount.into_owned());
    }
    let body = mount_body();
    let (mount, remote) = classify_body(path, &body);
    remote.then_some(mount)
}
// The first path held by a remote mount, with that mount's root. Each folder is classified once, so many files stay cheap.
pub(crate) fn first_remote(paths: &[PathBuf]) -> Option<(&PathBuf, PathBuf)> {
    let Ok(table) = mount_table() else {
        return paths
            .iter()
            .find_map(|path| Some((path, remote_mount(path)?)));
    };
    let mut mounts = crate::backend::mountinfo::ByParent::new(table);
    paths.iter().find_map(|path| {
        let (mount, remote) = mounts.classify(path);
        remote.then_some((path, mount))
    })
}
// The operation's sentence with its mount filled in.
pub fn slow_sentence(mount: &Path, sentence: &str) -> String {
    sentence.replace("{mount}", &mount.display().to_string())
}
// A remote write runs on its own worker with the deadline, a local write runs inline with no hop; the deadline is a parameter so tests hold a worker past a short bound instead of the production five seconds.
#[cfg(test)]
pub fn slow_write_with<T: Send + 'static>(
    path: &Path,
    body: &str,
    where_: &str,
    deadline: Duration,
    f: impl FnOnce() -> Result<T, FleaError> + Send + 'static,
) -> SlowWrite<T> {
    #[cfg(test)]
    CALLS.with(|calls| calls.set(calls.get() + 1));
    let (mount, remote) = classify_body(path, body);
    if !remote {
        return SlowWrite::Ready(f());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(deadline) {
        Ok(done) => SlowWrite::Ready(done),
        // A write still running is never a failure and never marks its mount: its worker reports late.
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => SlowWrite::Slow { mount, rx },
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            SlowWrite::Ready(Err(internal_failure(where_, path)))
        }
    }
}
// Thread-local, so parallel suites never see each other's calls; tests reset it with test_reset.
#[cfg(test)]
thread_local! {
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
// One thread's refusal fixture is isolated from parallel tests that clear the production stuck table.
#[cfg(test)]
thread_local! {
    static TEST_STUCK: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
// The guard restores the previous fixture even when a wire assertion panics.
#[cfg(test)]
pub(crate) struct StuckGuard(Option<PathBuf>);
// Holds the real bound on its stuck-mount error path without a clock or remote filesystem.
#[cfg(test)]
pub(crate) fn test_hold_stuck(mount: PathBuf) -> StuckGuard {
    StuckGuard(TEST_STUCK.with(|slot| slot.replace(Some(mount))))
}
#[cfg(test)]
impl Drop for StuckGuard {
    fn drop(&mut self) {
        TEST_STUCK.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}
// Thread-local, so one suite mapping its sandbox onto a fake mount never leaks into the next.
#[cfg(test)]
thread_local! {
    static TEST_BODY: std::cell::RefCell<Option<std::sync::Arc<mount_cache::MountSnapshot>>> = const { std::cell::RefCell::new(None) };
}
// Holds mount_body on the fake table until the guard drops, so a sandbox reads as remote.
#[cfg(test)]
pub struct BodyGuard;
// Maps mount_body onto the fake table; the worker never reads it, so holding it is race free.
#[cfg(test)]
pub fn test_hold_body(body: String) -> BodyGuard {
    TEST_BODY.with(|slot| *slot.borrow_mut() = Some(mount_cache::MountSnapshot::from_body(body)));
    BodyGuard
}
// Dropping the guard hands mount_body back to the live table, so no later test reads the fake one.
#[cfg(test)]
impl Drop for BodyGuard {
    fn drop(&mut self) {
        TEST_BODY.with(|slot| *slot.borrow_mut() = None);
    }
}
#[cfg(test)]
pub(super) fn note_call() {
    CALLS.with(|calls| calls.set(calls.get() + 1));
}
// How many bounded calls this thread made since the last reset, local or remote alike.
#[cfg(test)]
pub fn test_calls() -> usize {
    CALLS.with(|calls| calls.get())
}
// Resets this thread's call count; the stuck table is shared by parallel tests, each keying its marks by its own mount, so a clear would land inside another test.
#[cfg(test)]
pub fn test_reset() {
    CALLS.with(|calls| calls.set(0));
}
#[cfg(test)]
use listing::hand_back_late;
#[cfg(test)]
pub use listing::list_dir;
pub(crate) use listing::{list_dir_known, list_open, scan_dir, Ask};
pub use listing::{ListErr, ListOut};
#[path = "iomount_listing.rs"]
mod listing;
#[path = "iomount_pace.rs"]
mod pace;
use pace::{run_bounded, run_paced};
#[cfg(test)]
pub(crate) use pace::test_hold_read_cap_limit;
pub(super) use pace::{Delivery, ReadLaunch, ReadLaunchError, ReadTask};
pub(crate) use pace::{call_on_mount, call_paced_capped_in, call_paced_in, is_sshfs_in, Pace, ReadCap};

#[cfg(test)]
#[path = "iomount_tests.rs"]
mod tests;
