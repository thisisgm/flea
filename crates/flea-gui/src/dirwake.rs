//! Wakes idle workers through inotify, with a slowing timed poll while any required watch is unavailable.
use crate::backoff::Backoff;
use std::{
    collections::HashMap,
    ffi::{c_int, c_uint, c_void, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

mod mounts;
mod watch;
pub(crate) use mounts::MountEvents;

// SAFETY: The declarations match Linux libc, including the repr(C) PollFd layout.
unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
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
const IN_DELETE_SELF: u32 = 0x400;
const IN_IGNORED: u32 = 0x8000;
// struct inotify_event: wd, mask, cookie and len, each 4 bytes, then len bytes of name.
const EVENT_HEADER: usize = 16;
// A read buffer must fit at least one event with a NAME_MAX name.
const DRAIN_BYTES: usize = 4096;
// Bound each drain so continuous writes cannot starve re-arming or shutdown.
const MAX_DRAIN_READS: usize = 16;
// poll takes milliseconds, so round the remaining nanoseconds up to a whole millisecond.
const NANOS_PER_MILLISECOND: u128 = 1_000_000;

struct Fd(c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: This Fd owns the live descriptor and closes it once on drop.
            unsafe { close(self.0) };
        }
    }
}

/// Stops the wake thread when dropped; the worker that owns it holds it for as long as it wants wakes.
#[must_use = "dropping the handle stops the wakes"]
pub(crate) struct DirWake {
    signal: Arc<Fd>,
    stopped: Arc<AtomicBool>,
}

impl DirWake {
    /// The worker's read found a change, so the fallback poll starts again from its first, shortest wait.
    pub(crate) fn found_change(&self) {
        self.signal();
    }

    fn signal(&self) {
        let one = 1u64;
        // SAFETY: The Arc keeps the eventfd open and one provides exactly eight initialized bytes.
        while unsafe { write(self.signal.0, (&raw const one).cast(), size_of::<u64>()) } < 0 {
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

impl Drop for DirWake {
    fn drop(&mut self) {
        // Set before the signal, so the thread that reads the signal sees the stop.
        self.stopped.store(true, Ordering::Release);
        self.signal();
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

// Sample input: struct inotify_event { wd, mask, cookie, len, name[len] } with NUL-padded name bytes.
fn events(mut bytes: &[u8]) -> impl Iterator<Item = (c_int, u32, &[u8])> {
    std::iter::from_fn(move || {
        let header = bytes.get(..EVENT_HEADER)?;
        let word = |at| u32::from_ne_bytes(header[at..at + 4].try_into().expect("inotify word"));
        let wd = word(0) as c_int;
        let mask = word(4);
        let length = word(12) as usize;
        let name = bytes[EVENT_HEADER..].get(..length)?;
        let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
        bytes = &bytes[EVENT_HEADER + length..];
        Some((wd, mask, name))
    })
}

fn matches_events(bytes: &[u8], watches: &Watches) -> bool {
    events(bytes).any(|(wd, mask, name)| {
        mask & IN_IGNORED == 0
            && (wd == -1
                || watches.get(&wd).is_some_and(|filters| {
                    name.is_empty()
                        || filters.iter().any(|filter| {
                            filter
                                .as_ref()
                                .is_none_or(|filter| filter.as_bytes() == name)
                        })
                }))
    })
}

fn drain(
    inotify: c_int,
    buf: &mut [u8],
    watches: &Watches,
    observe: &mut impl FnMut(&[u8]),
) -> bool {
    let mut changed = false;
    for _ in 0..MAX_DRAIN_READS {
        // SAFETY: The caller keeps inotify open and buf is writable for its full length.
        let read = unsafe { read(inotify, buf.as_mut_ptr().cast(), buf.len()) };
        let Ok(read @ 1..) = usize::try_from(read) else {
            break;
        };
        let batch = &buf[..read];
        observe(batch);
        changed |= matches_events(batch, watches);
    }
    changed
}

/// Calls `wake` on changes, or on a poll that slows from `tick` if a watch fails, until it returns false or the handle drops.
pub(crate) fn start(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: impl FnMut() -> bool + Send + 'static,
) -> io::Result<DirWake> {
    start_mounts(name, dirs, tick, wake, MountEvents::Off)
}

/// Reports whether each wake includes an inotify event.
pub(crate) fn start_events(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: impl FnMut(bool) -> bool + Send + 'static,
) -> io::Result<DirWake> {
    start_loop(
        name,
        dirs,
        tick,
        wake,
        true,
        (|| {}, |_| {}),
        MountEvents::Off,
    )
}

pub(crate) fn start_mounts(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: impl FnMut() -> bool + Send + 'static,
    mounts: MountEvents,
) -> io::Result<DirWake> {
    start_loop(
        name,
        dirs,
        tick,
        move |_| wake(),
        true,
        (|| {}, |_| {}),
        mounts,
    )
}

// `inotify` false stands in for a kernel without it, so a test can drive the fallback.
#[cfg(test)]
fn start_with(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: impl FnMut() -> bool + Send + 'static,
    inotify_enabled: bool,
    before_rearm: impl FnMut() + Send + 'static,
) -> io::Result<DirWake> {
    start_observed(
        name,
        dirs,
        tick,
        wake,
        inotify_enabled,
        before_rearm,
        |_| {},
    )
}

#[cfg(test)]
fn start_observed(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: impl FnMut() -> bool + Send + 'static,
    inotify_enabled: bool,
    before_rearm: impl FnMut() + Send + 'static,
    observe: impl FnMut(&[u8]) + Send + 'static,
) -> io::Result<DirWake> {
    start_loop(
        name,
        dirs,
        tick,
        move |_| wake(),
        inotify_enabled,
        (before_rearm, observe),
        MountEvents::Off,
    )
}

fn start_loop(
    name: &'static str,
    dirs: Vec<DirWatch>,
    tick: Duration,
    mut wake: impl FnMut(bool) -> bool + Send + 'static,
    inotify_enabled: bool,
    (mut before_rearm, mut observe): (
        impl FnMut() + Send + 'static,
        impl FnMut(&[u8]) + Send + 'static,
    ),
    mut mounts: MountEvents,
) -> io::Result<DirWake> {
    let inotify = Fd(if inotify_enabled {
        // SAFETY: These valid flags request a fresh nonblocking inotify fd that Fd owns on success.
        unsafe { inotify_init1(NONBLOCK | CLOEXEC) }
    } else {
        -1
    });
    let inotify_error = (inotify.0 < 0 && inotify_enabled).then(io::Error::last_os_error);
    // SAFETY: These valid flags request a fresh nonblocking eventfd that Fd owns on success.
    let signal = Fd(unsafe { eventfd(0, NONBLOCK | CLOEXEC) });
    if signal.0 < 0 {
        return Err(io::Error::last_os_error());
    }
    let (signal, stopped) = (Arc::new(signal), Arc::new(AtomicBool::new(false)));
    let (mut told, mut held) = (vec![false; dirs.len()], Watches::new());
    if let Some(error) = inotify_error {
        eprintln!("flea-gui: {name} wake: inotify: {error}; changes wait for the poll");
    }
    // Subscribe before arming paths so a concurrent mount change queues another arm.
    let _ = mounts.descriptor();
    // Armed before this returns, so a change made right after start is never missed.
    let mut armed = inotify.0 >= 0 && watch::arm(inotify.0, name, &dirs, &mut told, &mut held);
    let (signalled, stopping) = (signal.clone(), stopped.clone());
    thread::Builder::new()
        .name(format!("flea-{name}-wake"))
        .spawn(move || {
            // Move whole Fd values into the thread so their descriptors stay open.
            let (inotify, signalled) = (inotify, signalled);
            let mut buf = [0u8; DRAIN_BYTES];
            let mut backoff = Backoff::new(tick);
            let mut due = Instant::now() + backoff.wait();
            loop {
                let (mount_fd, renewed) = mounts.descriptor();
                let missing_mounts = mount_fd.fd < 0 && !matches!(mounts, MountEvents::Off);
                let timed = !armed || missing_mounts;
                // A renewed subscription needs a re-arm for topology changes missed while closed.
                let wait = if renewed {
                    0
                } else if !timed {
                    -1
                } else {
                    let left = due.saturating_duration_since(Instant::now());
                    c_int::try_from(left.as_nanos().div_ceil(NANOS_PER_MILLISECOND))
                        .unwrap_or(c_int::MAX)
                };
                // poll skips a negative fd when mountinfo or inotify is unavailable.
                let mut fds = [
                    PollFd {
                        fd: inotify.0,
                        events: POLLIN,
                        revents: 0,
                    },
                    PollFd {
                        fd: signalled.0,
                        events: POLLIN,
                        revents: 0,
                    },
                    mount_fd,
                ];
                // SAFETY: fds is a writable array of fds.len() repr(C) entries, with live descriptors or -1.
                let ready = unsafe { poll(fds.as_mut_ptr(), fds.len(), wait) };
                if fds[1].revents != 0 {
                    #[cfg(test)]
                    edge_tests::pause_before_signal_drain(name);
                    let mut count = [0u8; size_of::<u64>()];
                    // SAFETY: The Arc keeps the eventfd open and count is writable for its full length.
                    unsafe { read(signalled.0, count.as_mut_ptr().cast(), count.len()) };
                    if stopping.load(Ordering::Acquire) {
                        return;
                    }
                    backoff.reset();
                    due = Instant::now() + backoff.wait();
                }
                if ready < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    thread::sleep(tick);
                }
                let event = fds[0].revents != 0 && drain(inotify.0, &mut buf, &held, &mut observe);
                let topology_changed = mounts.changed(fds[2].revents);
                let changed = event
                    || topology_changed
                    || renewed
                    || ready < 0
                    || (timed && Instant::now() >= due);
                if changed && inotify.0 >= 0 {
                    // Leave events arriving during arm queued for the next poll.
                    before_rearm();
                    armed = watch::arm(inotify.0, name, &dirs, &mut told, &mut held);
                }
                if changed {
                    if !wake(event) {
                        return;
                    }
                    if event || topology_changed || renewed {
                        backoff.reset();
                    } else {
                        backoff.grow();
                    }
                    due = Instant::now() + backoff.wait();
                }
            }
        })?;
    Ok(DirWake { signal, stopped })
}

#[cfg(test)]
#[path = "dirwake_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "dirwake_edge_tests.rs"]
mod edge_tests;
