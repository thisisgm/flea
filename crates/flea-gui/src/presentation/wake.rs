//! Wakes the presentation worker as soon as a folder holding one of its inputs changes, and at least once per tick.
use async_channel::{Receiver, RecvError, Sender};
use async_io::Timer;
use futures_lite::future;
use std::{
    collections::HashMap,
    ffi::{c_char, c_int, c_void, CString, OsString},
    io,
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, net::UnixStream},
    },
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const IN_NONBLOCK: c_int = 0o4000;
const IN_CLOEXEC: c_int = 0o2_000_000;
const POLLIN: i16 = 1;
const IN_MODIFY: u32 = 0x2;
const IN_ATTRIB: u32 = 0x4;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
// Every way Omarchy or an editor replaces a file.
const MASK: u32 =
    IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE | IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE;
// A read buffer must fit at least one inotify event with a NAME_MAX name.
const DRAIN_BYTES: usize = 4096;

// Offsets in Linux struct inotify_event before the trailing, NUL-padded name.
const EVENT_HEADER: usize = 16;
const WD_BYTES: usize = size_of::<c_int>();
const NAME_LEN_AT: usize = 12;

pub(super) enum Signal {
    Wake,
    Portal(flea::desktop_theme::PortalAppearance),
    Stop,
}

pub(super) fn receive(
    signals: &Receiver<Signal>,
    until: Instant,
) -> Result<Option<Signal>, RecvError> {
    future::block_on(future::or(
        async { signals.recv().await.map(Some) },
        async {
            Timer::at(until).await;
            Ok(None)
        },
    ))
}

// Waits up to `pause`, or only until a wake when `woken` ends it; false once the service stopped.
pub(super) fn waited(
    signals: &Receiver<Signal>,
    pause: Duration,
    woken: bool,
    portal: &mut Option<flea::desktop_theme::PortalAppearance>,
) -> bool {
    let until = Instant::now() + pause;
    loop {
        match receive(signals, until) {
            Ok(Some(Signal::Wake)) if woken => return true,
            Ok(Some(Signal::Wake)) => {}
            Ok(Some(Signal::Portal(next))) => {
                *portal = Some(next);
                if woken {
                    return true;
                }
            }
            Ok(None) => return true,
            Ok(Some(Signal::Stop)) | Err(_) => return false,
        }
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct DirWatch {
    pub dir: PathBuf,
    pub filter: Option<OsString>,
}

struct Watch {
    dir: CString,
    filter: Option<OsString>,
    told: bool,
}

struct Inotify(c_int);

type Filters = HashMap<c_int, Vec<Option<OsString>>>;

impl Inotify {
    // Re-arm paths after a theme directory is replaced, or a missing directory is created.
    fn arm(&self, dirs: &mut [Watch]) -> Filters {
        let mut filters: Filters = HashMap::new();
        for watch in dirs {
            let wd = unsafe { inotify_add_watch(self.0, watch.dir.as_ptr(), MASK) };
            if wd >= 0 {
                filters.entry(wd).or_default().push(watch.filter.clone());
                continue;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::NotFound && !std::mem::replace(&mut watch.told, true)
            {
                eprintln!(
                    "flea-gui: presentation wake: watch {}: {error}; its changes wait for the stat tick",
                    watch.dir.to_string_lossy()
                );
            }
        }
        filters
    }

    fn changed(&self, filters: &Filters) -> bool {
        let mut buf = [0u8; DRAIN_BYTES];
        let mut changed = false;
        loop {
            let n = unsafe { read(self.0, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return changed;
            }
            changed |= matches_event(&buf[..n as usize], filters);
        }
    }
}

// Sample input: wd, mask, cookie, name length, then a NUL-padded name such as gtk-4.0\0.
fn matches_event(mut bytes: &[u8], filters: &Filters) -> bool {
    while let Some(header) = bytes.get(..EVENT_HEADER) {
        let wd = c_int::from_ne_bytes(header[..WD_BYTES].try_into().expect("inotify wd"));
        let length = u32::from_ne_bytes(
            header[NAME_LEN_AT..]
                .try_into()
                .expect("inotify name length"),
        );
        let Some(name) = bytes[EVENT_HEADER..].get(..length as usize) else {
            return false;
        };
        let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
        if wd == -1
            || filters.get(&wd).is_some_and(|filters| {
                filters.iter().any(|filter| {
                    filter
                        .as_ref()
                        .is_none_or(|filter| filter.as_bytes() == name)
                })
            })
        {
            return true;
        }
        bytes = &bytes[EVENT_HEADER + length as usize..];
    }
    false
}

impl Drop for Inotify {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { close(self.0) };
        }
    }
}

/// The returned socket closes the worker's poll when its owner drops it.
pub(super) fn start(
    dirs: Vec<DirWatch>,
    tick: Duration,
    wake: Sender<Signal>,
) -> io::Result<UnixStream> {
    let (stop, stopping) = UnixStream::pair()?;
    let mut dirs: Vec<_> = dirs
        .into_iter()
        .filter_map(|dir| {
            Some(Watch {
                dir: CString::new(dir.dir.as_os_str().as_bytes()).ok()?,
                filter: dir.filter,
                told: false,
            })
        })
        .collect();
    let inotify = Inotify(unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) });
    let mut filters = if inotify.0 < 0 {
        eprintln!(
            "flea-gui: presentation wake: inotify: {}; theme changes wait for the stat tick",
            io::Error::last_os_error()
        );
        Filters::new()
    } else {
        // Arm before returning so an immediate change is visible.
        inotify.arm(&mut dirs)
    };
    thread::Builder::new()
        .name("flea-presentation-wake".into())
        .spawn(move || {
            let mut due = Instant::now() + tick;
            loop {
                let mut fds = [
                    PollFd {
                        fd: stopping.as_raw_fd(),
                        events: POLLIN,
                        revents: 0,
                    },
                    PollFd {
                        fd: inotify.0,
                        events: POLLIN,
                        revents: 0,
                    },
                ];
                let left = due.saturating_duration_since(Instant::now()).as_millis();
                let timeout = c_int::try_from(left).unwrap_or(c_int::MAX);
                unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout) };
                if fds[0].revents != 0 {
                    return;
                }
                let events = fds[1].revents != 0;
                let changed = events && inotify.changed(&filters);
                let ticked = Instant::now() >= due;
                if inotify.0 >= 0 && (events || ticked) {
                    filters = inotify.arm(&mut dirs);
                }
                if !ticked && !changed {
                    continue;
                }
                if wake.try_send(Signal::Wake).is_err() {
                    return;
                }
                due = Instant::now() + tick;
            }
        })?;
    Ok(stop)
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
