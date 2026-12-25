// Settled folder sizes by path, trusted only while every folder each one counted stays watched and unchanged.
use super::dirsize::{stat, walk_display_with, DirSize, Stop};
use super::inotifyburst::each_event;
use super::watch::{
    BUF, IN_CLOEXEC, IN_CREATE, IN_DELETE, IN_DELETE_SELF, IN_DONT_FOLLOW, IN_MODIFY,
    IN_MOVED_FROM, IN_MOVED_TO, IN_MOVE_SELF, IN_ONLYDIR, IN_Q_OVERFLOW,
};
use std::collections::HashMap;
#[cfg(test)]
use std::ffi::CString;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard, Weak,
};
use std::time::Instant;

// A write, a truncate, an entry made, removed or renamed, or the folder itself moving: anything that moves a recursive size.
const MASK: u32 = IN_MODIFY
    | IN_CREATE
    | IN_DELETE
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_DELETE_SELF
    | IN_MOVE_SELF
    | IN_ONLYDIR
    | IN_DONT_FOLLOW;
// One kernel watch per counted folder, across every size held; a walk that would pass the cap is walked again on every return.
// At least this many, and more where the box allows more.
pub(crate) const CAP: usize = 8192;
const MOST: usize = 65536;
// Pins let go under one hold of the lock, so the loop reads a kept size between two batches.
const RELEASE_BATCH: usize = 64;
// No instance yet; -1 is one this box refused.
const UNOPENED: c_int = -2;

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
}

struct Folder {
    pins: usize,
    changed: bool,
}

struct Inner {
    fd: c_int,
    cap: usize,
    folders: HashMap<c_int, Folder>,
    // One entry per pin let go whose watch still stands, so the cap counts it until the kernel has it back.
    retired: Vec<c_int>,
}

impl Inner {
    // The first change ends a folder's watch at once, so a busy tree costs one event and not a stream.
    fn changed(&mut self, wd: c_int) {
        if let Some(folder) = self.folders.get_mut(&wd)
            && !folder.changed
        {
            folder.changed = true;
            if self.fd >= 0 {
                // SAFETY: fd is the open inotify instance; an unknown wd only fails.
                unsafe { inotify_rm_watch(self.fd, wd) };
            }
        }
    }

    // An overflow or a dead descriptor has lost events, so every held folder counts as changed.
    fn all_changed(&mut self) {
        let wds: Vec<c_int> = self.folders.keys().copied().collect();
        for wd in wds {
            self.changed(wd);
        }
    }

    // A folder's watch goes with its last pin.
    fn release(&mut self, limit: usize) {
        for _ in 0..limit {
            let Some(wd) = self.retired.pop() else {
                return;
            };
            let Some(folder) = self.folders.get_mut(&wd) else {
                continue;
            };
            folder.pins -= 1;
            if folder.pins == 0 {
                let changed = folder.changed;
                self.folders.remove(&wd);
                if !changed && self.fd >= 0 {
                    // SAFETY: inotify_rm_watch takes two integers; the pump clears fd before it closes the descriptor.
                    unsafe { inotify_rm_watch(self.fd, wd) };
                }
            }
        }
    }
}

// One inotify instance per backend, shared by the size worker that arms it and the loop that reads its pins.
#[derive(Clone)]
pub struct TreeWatch(Arc<Mutex<Inner>>);

// Every program of this user shares the box's limit, so one backend takes an eighth of it at most.
fn cap() -> usize {
    let limit = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches");
    cap_of(&limit.unwrap_or_default())
}

// Sample input: "524288\n" answers 65536, "124000\n" 15500 and "8192\n" 8192.
pub(crate) fn cap_of(limit: &str) -> usize {
    (limit.trim().parse().unwrap_or(0) / 8).clamp(CAP, MOST)
}

fn lock<T>(inner: &Mutex<T>) -> MutexGuard<'_, T> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl TreeWatch {
    pub fn new() -> TreeWatch {
        TreeWatch(Arc::new(Mutex::new(Inner {
            fd: UNOPENED,
            cap: CAP,
            folders: HashMap::new(),
            retired: Vec::new(),
        })))
    }

    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        lock(&self.0).folders.len()
    }

    pub fn pins(&self) -> Pins {
        Pins {
            watch: Some(self.clone()),
            wds: Vec::new(),
            whole: true,
            root: None,
        }
    }

    // The walk calls this before it reads `dir`, so any change after that read fires.
    #[cfg(test)]
    pub fn arm(&self, pins: &mut Pins, dir: &Path) {
        if !pins.whole {
            return;
        }
        match CString::new(dir.as_os_str().as_encoded_bytes()) {
            Ok(path) => self.arm_cstr(pins, &path),
            Err(_) => pins.whole = false,
        }
    }

    fn arm_cstr(&self, pins: &mut Pins, dir: &CStr) {
        if !pins.whole {
            return;
        }
        let mut inner = lock(&self.0);
        if inner.fd == UNOPENED {
            inner.cap = if cfg!(test) { CAP } else { cap() };
            inner.fd = open(&self.0);
        }
        // A walk that starts while retired watches still drain takes their room instead of being refused.
        while inner.folders.len() >= inner.cap && !inner.retired.is_empty() {
            inner.release(RELEASE_BATCH);
        }
        let wd = if inner.fd >= 0 && inner.folders.len() < inner.cap {
            // SAFETY: inner.fd is open and dir is NUL-terminated and alive for the call.
            unsafe { inotify_add_watch(inner.fd, dir.as_ptr(), MASK) }
        } else {
            -1
        };
        let folder = (wd >= 0).then(|| {
            inner.folders.entry(wd).or_insert(Folder {
                pins: 0,
                changed: false,
            })
        });
        match folder {
            Some(folder) if !folder.changed => {
                folder.pins += 1;
                pins.wds.push(wd);
            }
            _ => pins.whole = false,
        }
    }
}

// The size worker's walk: the answer walk_cancellable gives, with a pin on every folder it read.
pub fn walk_watched(
    path: &Path,
    deadline: Instant,
    cancelled: &(dyn Fn() -> bool + Sync),
    watch: &TreeWatch,
) -> (DirSize, Pins) {
    if cancelled() {
        return (
            DirSize {
                bytes: 0,
                partial: true,
            },
            watch.pins(),
        );
    }
    let stop = || cancelled() || Instant::now() >= deadline;
    let mounts = super::iomount::mount_body();
    walk_pinned(path, Stop::Shared(&stop), watch, &mounts)
}

// A re-list's workers share one mount table and stop, and each row stays on its own worker.
pub(super) fn walk_pinned(
    path: &Path,
    stop: Stop<'_>,
    watch: &TreeWatch,
    mounts: &str,
) -> (DirSize, Pins) {
    let pins = Mutex::new(watch.pins());
    let whole = AtomicBool::new(true);
    let pin = |dir: &File, (dev, ino, _): stat::Identity| {
        if !whole.load(Ordering::Relaxed) {
            return;
        }
        let mut pins = lock(&pins);
        // The root is pinned by the traversal before it dispatches any child.
        if pins.root.is_none() {
            pins.root = Some((dev, ino));
        }
        let mut buf = [0; 32];
        watch.arm_cstr(&mut pins, stat::held(dir, true, &mut buf));
        whole.store(pins.whole, Ordering::Relaxed);
    };
    let (size, linked) = walk_display_with(path, stop, mounts, None, Some(&pin));
    let mut pins = pins.into_inner().unwrap_or_else(|p| p.into_inner());
    // A write fires only the folder of the name it went through, so a file named outside the tree keeps nothing; see "Deliberate corners".
    if linked {
        pins.whole = false;
    }
    (size, pins)
}

// The pump owns the descriptor and holds only a weak handle, so it ends at its first wake after the last handle goes.
fn open(shared: &Arc<Mutex<Inner>>) -> c_int {
    let fd = unsafe { inotify_init1(IN_CLOEXEC) };
    if fd < 0 {
        return -1;
    }
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let weak = Arc::downgrade(shared);
    match std::thread::Builder::new()
        .name("flea-sizewatch".into())
        .spawn(move || pump(owned, weak))
    {
        Ok(_) => fd,
        Err(_) => -1,
    }
}

fn pump(fd: OwnedFd, shared: Weak<Mutex<Inner>>) {
    let mut buf = [0u8; BUF];
    loop {
        let n = unsafe { read(fd.as_raw_fd(), buf.as_mut_ptr() as *mut c_void, BUF) };
        if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let mut inner = lock(&shared);
        if n <= 0 {
            inner.all_changed();
            inner.fd = -1;
            return;
        }
        each_event(&buf[..n as usize], |wd, mask| {
            if mask & IN_Q_OVERFLOW != 0 {
                inner.all_changed();
            } else {
                inner.changed(wd);
            }
        });
    }
}

// The watches one walk armed, one per folder it read; an empty set never armed its own start.
#[derive(Default)]
pub struct Pins {
    watch: Option<TreeWatch>,
    wds: Vec<c_int>,
    whole: bool,
    // The walked folder's (device, inode), since a rename above it fires no watch below.
    root: Option<(u64, u64)>,
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    let meta = super::dirsize::stat::at(path)?;
    Some((meta.dev, meta.ino))
}

impl Pins {
    // Every counted folder watched from before its read, and none changed since.
    pub fn fresh(&self) -> bool {
        let Some(watch) = &self.watch else {
            return false;
        };
        if !self.whole || self.wds.is_empty() {
            return false;
        }
        let inner = lock(&watch.0);
        self.wds
            .iter()
            .all(|wd| inner.folders.get(wd).is_some_and(|folder| !folder.changed))
    }
}

impl Pins {
    pub(crate) fn watches(&self) -> usize {
        self.wds.len()
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        let Some(watch) = &self.watch else { return };
        lock(&watch.0).retired.append(&mut self.wds);
        loop {
            let mut inner = lock(&watch.0);
            if inner.retired.is_empty() {
                inner.retired = Vec::new();
                return;
            }
            inner.release(RELEASE_BATCH);
            drop(inner);
            std::thread::yield_now();
        }
    }
}

#[path = "dirsizesettled.rs"]
mod settled;
pub use settled::Settled;

#[cfg(test)]
#[path = "dirsizewatch_tests.rs"]
mod tests;

#[cfg(test)]
thread_local! {
    pub(super) static SNAPSHOT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
