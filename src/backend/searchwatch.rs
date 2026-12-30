// A search session owns its recursive inotify instance and joins its pump before closing either descriptor.
use super::events::Event;
use crate::backend::events::Sender;
use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_int, c_void, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const IGNORED: u32 = 0x8000;
pub(crate) const OVERFLOW: u32 = 0x4000;
const UNMOUNT: u32 = 0x2000;
const DELETE_SELF: u32 = 0x400;
const MOVE_SELF: u32 = 0x800;
const ATTRIB: u32 = 0x4;
const CLOSE_WRITE: u32 = 0x8;
const CREATE: u32 = 0x100;
const DELETE: u32 = 0x200;
const MOVED_FROM: u32 = 0x40;
const MOVED_TO: u32 = 0x80;
const STRUCTURAL: u32 = CREATE | DELETE | MOVED_FROM | MOVED_TO;
const ISDIR: u32 = 0x4000_0000;
const MASK: u32 =
    STRUCTURAL | ATTRIB | CLOSE_WRITE | DELETE_SELF | MOVE_SELF | UNMOUNT;
pub(super) const TOUCHED_CAP: usize = 4096;
#[path = "searchwatch_events.rs"]
mod events;
#[path = "searchwatch_arrivals.rs"]
mod arrivals;
pub(super) use arrivals::FileArrivals;
pub(super) use events::LostTouch;

const FLAGS: c_int = 0x80000 | 0x800;
static NEXT: AtomicUsize = AtomicUsize::new(1);

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, name: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
    fn eventfd(init: u32, flags: c_int) -> c_int;
    fn read(fd: c_int, bytes: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, bytes: *const c_void, count: usize) -> isize;
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RowTouch {
    Destination,
    Close,
    Changed,
    OwnWrite,
}

#[derive(Default)]
pub(crate) struct Delta {
    pub dirs: BTreeSet<PathBuf>,
    pub resets: BTreeSet<PathBuf>,
    // Paths needing a row or directory-size check, bounded for large batches.
    pub touched: BTreeSet<PathBuf>,
    pub(super) row_touches: BTreeMap<PathBuf, RowTouch>,
    pub touched_all: bool,
    pub(super) file_arrivals: FileArrivals,
    pub(super) lost_touch: Option<LostTouch>,
    pub kernel_overflow: bool,
    pub failed: bool,
}

impl Delta {
    pub(crate) fn is_empty(&self) -> bool {
        self.dirs.is_empty()
            && self.resets.is_empty()
            && self.touched.is_empty()
            && !self.touched_all
            && !self.kernel_overflow
            && !self.failed
    }

    pub(crate) fn has_structural(&self) -> bool {
        !self.dirs.is_empty() || !self.resets.is_empty() || self.kernel_overflow || self.failed
    }

    pub(super) fn record_touched(&mut self, path: PathBuf) {
        if self.touched_all {
            return;
        }
        if self.touched.len() >= TOUCHED_CAP && !self.touched.contains(&path) {
            self.lose_touches();
        } else {
            self.touched.insert(path);
        }
    }

    pub(super) fn record_row_touch(&mut self, path: PathBuf, kind: RowTouch) {
        if !self.touched_all {
            self.record_touched(path.clone());
        }
        if self.touched_all {
            LostTouch::record(&mut self.lost_touch, &path, kind);
        } else {
            let recorded = self.row_touches.entry(path).or_insert(kind);
            *recorded = (*recorded).max(kind);
        }
    }

    pub(super) fn lose_touches(&mut self) {
        for (path, kind) in &self.row_touches {
            LostTouch::record(&mut self.lost_touch, path, *kind);
        }
        self.touched.clear();
        self.row_touches.clear();
        self.touched_all = true;
    }

    pub(super) fn merge_touches(&mut self, other: Self) {
        self.kernel_overflow |= other.kernel_overflow;
        self.file_arrivals.merge(other.file_arrivals);
        if other.touched_all {
            self.lose_touches();
        }
        for path in other.touched {
            if self.touched_all {
                break;
            }
            self.record_touched(path);
        }
        if self.touched_all {
            // Paths may have been discarded before their row reasons were transferred.
            if let Some(lost) = other.lost_touch {
                LostTouch::merge(&mut self.lost_touch, lost);
            }
            for (path, kind) in other.row_touches {
                LostTouch::record(&mut self.lost_touch, &path, kind);
            }
        } else {
            for (path, kind) in other.row_touches {
                let recorded = self.row_touches.entry(path).or_insert(kind);
                *recorded = (*recorded).max(kind);
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Burst {
    pub any: bool,
    pub structural: bool,
    pub urgent: bool,
}

struct State {
    fd: Option<OwnedFd>,
    dirs: HashMap<c_int, PathBuf>,
    paths: BTreeMap<PathBuf, c_int>,
    retired: HashSet<c_int>,
    refused: BTreeSet<PathBuf>,
    delta: Delta,
    signalled: bool,
}

pub(crate) struct Core {
    root: PathBuf,
    hidden: bool,
    state: Mutex<State>,
    reader: Mutex<()>,
    pub token: usize,
    events: Sender<Event>,
    stopped: AtomicBool,
    unmounted: AtomicBool,
    #[cfg(test)]
    pub(crate) refuse: AtomicBool,
}

pub(crate) struct Watch {
    pub core: Arc<Core>,
    stop: Option<OwnedFd>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    pub(crate) fn new(root: &Path, hidden: bool, events: Sender<Event>) -> Watch {
        let fd = unsafe { inotify_init1(FLAGS) };
        let stop = unsafe { eventfd(0, FLAGS) };
        let fd = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) });
        let stop = (stop >= 0).then(|| unsafe { OwnedFd::from_raw_fd(stop) });
        let failed = fd.is_none() || stop.is_none();
        let core = Arc::new(Core {
            root: root.to_path_buf(),
            hidden,
            token: NEXT.fetch_add(1, Ordering::Relaxed),
            events,
            stopped: AtomicBool::new(false),
            unmounted: AtomicBool::new(false),
            reader: Mutex::new(()),
            state: Mutex::new(State {
                fd,
                dirs: HashMap::new(),
                paths: BTreeMap::new(),
                retired: HashSet::new(),
                refused: BTreeSet::new(),
                delta: Delta {
                    failed,
                    ..Delta::default()
                },
                signalled: false,
            }),
            #[cfg(test)]
            refuse: AtomicBool::new(false),
        });
        let mut watch = Watch {
            core,
            stop,
            handle: None,
        };
        if !failed {
            watch.core.arm(Path::new(""));
            let core = Arc::clone(&watch.core);
            let fd = core.state.lock().unwrap().fd.as_ref().unwrap().as_raw_fd();
            let stop = watch.stop.as_ref().unwrap().as_raw_fd();
            watch.handle = Some(std::thread::spawn(move || {
                super::searchwatchpump::pump(core, fd, stop)
            }));
        }
        watch
    }

    pub(crate) fn stop_pump(&mut self) {
        let Some(handle) = self.handle.take() else { return };
        if let Some(stop) = &self.stop {
            let value = 1u64;
            unsafe {
                write(
                    stop.as_raw_fd(),
                    (&value as *const u64).cast(),
                    std::mem::size_of::<u64>(),
                );
            }
        }
        let _ = handle.join();
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.core.stopped.store(true, Ordering::Release);
        self.stop_pump();
        let mut state = self.core.state.lock().unwrap();
        state.fd.take();
        state.paths.clear();
        state.dirs.clear();
    }
}

impl Core {
    // Remote directories are snapshots, never recursive inotify registrations, including patch and replacement hooks.
    pub(crate) fn arm_local(&self, rel: &Path, body: &str) -> bool {
        if self.stopped.load(Ordering::Acquire) {
            return false;
        }
        if super::iomount::is_remote(&self.root.join(rel), body) {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::retire_watches(rel, &mut state);
            return true;
        }
        self.arm(rel)
    }

    pub(crate) fn unmounted(&self) -> bool {
        self.unmounted.load(Ordering::Acquire)
    }

    pub(crate) fn covers_directory(&self, rel: &Path) -> bool {
        self.state.lock().unwrap().paths.contains_key(rel)
    }

    // Registration and decoding share a lock, so no reader resolves a new descriptor through an old path.
    pub(crate) fn arm(&self, rel: &Path) -> bool {
        if self.stopped.load(Ordering::Acquire) {
            return false;
        }
        let mut state = self.state.lock().unwrap();
        self.arm_locked(rel, &mut state)
    }

    pub(super) fn arm_batch<'a>(
        &self,
        paths: impl Iterator<Item = (&'a Path, &'a mut bool)>,
        cancel: &AtomicBool,
    ) {
        let mut state = self.state.lock().unwrap();
        for (rel, failed) in paths {
            if cancel.load(Ordering::Relaxed) || self.stopped.load(Ordering::Acquire) {
                break;
            }
            *failed = !self.arm_locked(rel, &mut state);
        }
    }

    fn arm_locked(&self, rel: &Path, state: &mut State) -> bool {
        if state.paths.contains_key(rel) {
            return true;
        }
        #[cfg(test)]
        if self.refuse.load(Ordering::Relaxed) {
            state.delta.dirs.insert(rel.to_path_buf());
            return false;
        }
        let path = CString::new(self.root.join(rel).as_os_str().as_bytes());
        let valid_path = path.is_ok();
        let fd = state.fd.as_ref().map(AsRawFd::as_raw_fd);
        let wd = match (fd, path) {
            (Some(fd), Ok(path)) => unsafe {
                inotify_add_watch(fd, path.as_ptr(), MASK | 0x0100_0000 | 0x0200_0000)
            },
            _ => -1,
        };
        if wd < 0 {
            if fd.is_some()
                && valid_path
                && !rel.as_os_str().is_empty()
                && matches!(
                    std::io::Error::last_os_error().raw_os_error(),
                    Some(2 | 20 | 40)
                )
            {
                return true;
            }
            state.delta.dirs.insert(rel.to_path_buf());
            return false;
        }
        if let Some(old) = state.dirs.insert(wd, rel.to_path_buf()) {
            state.paths.remove(&old);
        }
        state.paths.insert(rel.to_path_buf(), wd);
        true
    }

    // Local failures retry on later watch activity. Remote folders are explicit snapshots.
    pub(crate) fn note_refusal(&self, rel: &Path, body: &str, failed: bool) -> bool {
        let retry = failed && !super::iomount::is_remote(&self.root.join(rel), body);
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if failed {
            if retry {
                state.delta.dirs.insert(rel.to_path_buf());
            }
            state.refused.insert(rel.to_path_buf())
        } else {
            state.refused.remove(rel);
            false
        }
    }

    // Retired descriptors ignore buffered payloads until their IN_IGNORED barrier, including a reused integer.
    pub(crate) fn forget(&self, rel: &Path) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.refused.retain(|path| !path.starts_with(rel));
        Self::retire_watches(rel, &mut state);
    }

    fn retire_watches(rel: &Path, state: &mut State) {
        let gone: Vec<_> = state
            .paths
            .range(rel.to_path_buf()..)
            .take_while(|(path, _)| path.starts_with(rel))
            .map(|(path, _)| path.clone())
            .collect();
        for path in gone {
            if let Some(wd) = state.paths.remove(&path) {
                state.dirs.remove(&wd);
                if let Some(fd) = &state.fd
                    && unsafe { inotify_rm_watch(fd.as_raw_fd(), wd) } == 0 {
                        state.retired.insert(wd);
                    }
            }
        }
    }

    fn signal(&self, state: &mut State) {
        if !state.signalled {
            state.signalled = true;
            let _ = self.events.send(Event::SearchDelta(self.token));
        }
    }
}

#[cfg(test)]
#[path = "searchwatch_tests.rs"]
mod tests;
