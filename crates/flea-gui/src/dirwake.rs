//! Wakes a worker when a folder holding one of its inputs changes, so an idle window sleeps.
//!
//! While inotify watches every folder the thread blocks in `poll` with no timeout. A folder that is
//! not there yet is watched through its nearest existing parent, which sees it arrive, and the next
//! wake arms the folder itself. The worker's old poll, once per `tick`, remains only while inotify
//! is unavailable or refuses a watch (the per-user watch limit, a permission error).
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, c_int, c_uint, c_void, CString, OsString},
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
    fn eventfd(initval: c_uint, flags: c_int) -> c_int;
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

// IN_NONBLOCK and IN_CLOEXEC share O_NONBLOCK's and O_CLOEXEC's values, as do EFD_NONBLOCK and EFD_CLOEXEC.
const NONBLOCK: c_int = 0o4000;
const CLOEXEC: c_int = 0o2_000_000;
const POLLIN: i16 = 1;
const IN_MODIFY: u32 = 0x2;
const IN_ATTRIB: u32 = 0x4;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_DELETE_SELF: u32 = 0x400;
const IN_MOVE_SELF: u32 = 0x800;
const IN_ONLYDIR: u32 = 1 << 24;
const IN_DONT_FOLLOW: u32 = 1 << 25;
const IN_IGNORED: u32 = 0x8000;
// struct inotify_event: wd, mask, cookie and len, each 4 bytes, then len bytes of name.
const EVENT_HEADER: usize = 16;
// Every way Omarchy or an editor replaces a file, and the folder itself going, so the next wake re-arms.
const MASK: u32 = IN_MODIFY
    | IN_ATTRIB
    | IN_CLOSE_WRITE
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF;
// A read buffer must fit at least one event with a NAME_MAX name.
const DRAIN_BYTES: usize = 4096;

struct Fd(c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { close(self.0) };
        }
    }
}

/// Stops the wake thread when dropped; the worker that owns it holds it for as long as it wants wakes.
#[must_use = "dropping the handle stops the wakes"]
pub(crate) struct DirWake {
    stop: Arc<Fd>,
}

impl Drop for DirWake {
    fn drop(&mut self) {
        let one = 1u64;
        while unsafe { write(self.stop.0, (&raw const one).cast(), size_of::<u64>()) } < 0 {
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct DirWatch {
    pub dir: PathBuf,
    pub filter: Option<OsString>,
}

impl DirWatch {
    pub(crate) fn file(path: &Path) -> Option<Self> {
        Some(Self {
            dir: path.parent()?.to_path_buf(),
            filter: Some(path.file_name()?.to_os_string()),
        })
    }
}

impl From<PathBuf> for DirWatch {
    fn from(dir: PathBuf) -> Self {
        Self { dir, filter: None }
    }
}

type Watches = HashMap<c_int, Vec<Option<OsString>>>;

fn matches_events(mut bytes: &[u8], watches: &Watches) -> bool {
    while let Some(header) = bytes.get(..EVENT_HEADER) {
        let word = |at| u32::from_ne_bytes(header[at..at + 4].try_into().expect("inotify word"));
        let wd = word(0) as c_int;
        let mask = word(4);
        let length = word(12) as usize;
        let Some(name) = bytes[EVENT_HEADER..].get(..length) else {
            break;
        };
        let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
        if mask & IN_IGNORED == 0
            && (wd == -1
                || watches.get(&wd).is_some_and(|filters| {
                    name.is_empty()
                        || filters.iter().any(|filter| {
                            filter
                                .as_ref()
                                .is_none_or(|filter| filter.as_bytes() == name)
                        })
                }))
        {
            return true;
        }
        bytes = &bytes[EVENT_HEADER + length..];
    }
    false
}

fn drain(inotify: c_int, buf: &mut [u8], watches: &Watches) -> bool {
    let mut changed = false;
    // Bound each drain so continuous writes cannot starve re-arming or shutdown.
    for _ in 0..16 {
        let read = unsafe { read(inotify, buf.as_mut_ptr().cast(), buf.len()) };
        let Ok(read @ 1..) = usize::try_from(read) else {
            break;
        };
        changed |= matches_events(&buf[..read], watches);
    }
    changed
}

fn watch(inotify: c_int, path: &Path, mask: u32) -> io::Result<c_int> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let wd = unsafe { inotify_add_watch(inotify, path.as_ptr(), MASK | mask) };
    if wd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(wd)
}

fn arm_dir(
    inotify: c_int,
    spec: &DirWatch,
    placed: &mut Watches,
    stale: &mut HashSet<c_int>,
) -> io::Result<()> {
    let mut at = spec.dir.as_path();
    // Replacing a symlink above the watched directory leaves its old target alive.
    for ancestor in at.ancestors().skip(1) {
        if fs::symlink_metadata(ancestor).is_ok_and(|meta| meta.file_type().is_symlink()) {
            let link = watch(inotify, ancestor, IN_DONT_FOLLOW)?;
            placed.entry(link).or_default().push(None);
        }
    }
    let mut missing: Option<&Path> = None;
    loop {
        let path = if at.as_os_str().is_empty() {
            Path::new(".")
        } else {
            at
        };
        let symlink = fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
        if symlink {
            let link = watch(inotify, path, IN_DONT_FOLLOW)?;
            placed.entry(link).or_default().push(None);
        }
        let wd = match watch(inotify, path, IN_ONLYDIR) {
            Ok(wd) => wd,
            Err(error)
                if !symlink
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
            {
                let Some(parent) = at.parent() else {
                    return Err(error);
                };
                missing = Some(at);
                at = parent;
                continue;
            }
            // Keep the fallback if a directory or a symlink's target cannot be watched.
            Err(error) => return Err(error),
        };
        // Close the gap between discovering a missing child and arming its parent.
        if missing.is_some_and(Path::is_dir) {
            stale.insert(wd);
            at = &spec.dir;
            missing = None;
            continue;
        }
        let filter = missing
            .and_then(Path::file_name)
            .map(ToOwned::to_owned)
            .or_else(|| spec.filter.clone());
        placed.entry(wd).or_default().push(filter);
        return Ok(());
    }
}

fn arm_input(
    inotify: c_int,
    spec: &DirWatch,
    placed: &mut Watches,
    stale: &mut HashSet<c_int>,
) -> io::Result<()> {
    arm_dir(inotify, spec, placed, stale)?;
    let Some(file) = &spec.filter else {
        return Ok(());
    };
    let mut path = spec.dir.join(file);
    // Linux resolves at most 40 links; the paths in a loop still have their entries watched.
    for _ in 0..40 {
        let Ok(target) = fs::read_link(&path) else {
            break;
        };
        path.set_file_name(target);
        if let Some(target) = DirWatch::file(&path) {
            arm_dir(inotify, &target, placed, stale)?;
        }
    }
    Ok(())
}

// A missing directory is covered by a filtered ancestor until it exists.
fn arm(
    inotify: c_int,
    name: &str,
    dirs: &[DirWatch],
    told: &mut [bool],
    held: &mut Watches,
) -> bool {
    let mut all = true;
    let mut placed = Watches::new();
    let mut stale: HashSet<_> = held.keys().copied().collect();
    for (spec, told) in dirs.iter().zip(told) {
        if let Err(error) = arm_input(inotify, spec, &mut placed, &mut stale) {
            all = false;
            if !std::mem::replace(told, true) {
                eprintln!(
                    "flea-gui: {name} wake: watch {}: {error}; its changes wait for the poll",
                    spec.dir.display()
                );
            }
        }
    }
    for wd in stale
        .into_iter()
        .filter(|watch| !placed.contains_key(watch))
    {
        unsafe { inotify_rm_watch(inotify, wd) };
    }
    *held = placed;
    all
}

/// Calls `wake` after each change in `dirs`, and once per `tick` only while inotify cannot watch
/// them all; the thread ends when `wake` returns false or the handle is dropped.
pub(crate) fn start(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: impl FnMut() -> bool + Send + 'static,
) -> io::Result<DirWake> {
    start_with(name, dirs, tick, wake, true, || {})
}

// `inotify` false stands in for a kernel without it, so a test can drive the fallback.
fn start_with(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: impl FnMut() -> bool + Send + 'static,
    inotify_enabled: bool,
    mut before_rearm: impl FnMut() + Send + 'static,
) -> io::Result<DirWake> {
    let inotify = Fd(if inotify_enabled {
        unsafe { inotify_init1(NONBLOCK | CLOEXEC) }
    } else {
        -1
    });
    let inotify_error = (inotify.0 < 0 && inotify_enabled).then(io::Error::last_os_error);
    let stop = Fd(unsafe { eventfd(0, NONBLOCK | CLOEXEC) });
    if stop.0 < 0 {
        return Err(io::Error::last_os_error());
    }
    let stop = Arc::new(stop);
    let (mut told, mut held) = (vec![false; dirs.len()], Watches::new());
    if let Some(error) = inotify_error {
        eprintln!("flea-gui: {name} wake: inotify: {error}; changes wait for the poll");
    }
    // Armed before this returns, so a change made right after start is never missed.
    let mut armed = inotify.0 >= 0 && arm(inotify.0, name, &dirs, &mut told, &mut held);
    let stopping = stop.clone();
    thread::Builder::new()
        .name(format!("flea-{name}-wake"))
        .spawn(move || {
            // Whole bindings: the closure reads only `.0`, and capturing that field alone would leave
            // each `Fd` behind to close its descriptor as soon as `start` returns.
            let (inotify, stopping) = (inotify, stopping);
            let mut buf = [0u8; DRAIN_BYTES];
            let mut due = Instant::now() + tick;
            loop {
                let wait = if armed {
                    -1
                } else {
                    let left = due.saturating_duration_since(Instant::now());
                    c_int::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(c_int::MAX)
                };
                // poll skips a negative fd, so a missing inotify leaves only the stop descriptor.
                let mut fds = [
                    PollFd {
                        fd: inotify.0,
                        events: POLLIN,
                        revents: 0,
                    },
                    PollFd {
                        fd: stopping.0,
                        events: POLLIN,
                        revents: 0,
                    },
                ];
                let ready = unsafe { poll(fds.as_mut_ptr(), fds.len(), wait) };
                if fds[1].revents != 0 {
                    return;
                }
                if ready < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    thread::sleep(tick);
                }
                let event = fds[0].revents != 0 && drain(inotify.0, &mut buf, &held);
                let changed = event || ready < 0 || (!armed && Instant::now() >= due);
                if changed && inotify.0 >= 0 {
                    // Leave events arriving during arm queued for the next poll.
                    before_rearm();
                    armed = arm(inotify.0, name, &dirs, &mut told, &mut held);
                }
                if changed {
                    if !wake() {
                        return;
                    }
                    due = Instant::now() + tick;
                }
            }
        })?;
    Ok(DirWake { stop })
}

#[cfg(test)]
#[path = "dirwake_tests.rs"]
pub(crate) mod tests;
