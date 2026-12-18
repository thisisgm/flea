//! Event-driven discovery from mountinfo, settled udev events and runtime directories.
#[path = "watch_inotify.rs"]
mod inotify;
#[path = "watch_sys.rs"]
mod sys;

use async_channel::{Receiver, Sender, TrySendError};
use inotify::Inotify;
use std::{
    ffi::c_int,
    fs::File,
    io,
    os::fd::{AsRawFd, OwnedFd},
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use sys::*;

#[cfg(test)]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(test)]
pub(super) use {inotify::Inotify as InotifyWatch, sys::parse_uevent};

pub(crate) const SETTLE: Duration = Duration::from_millis(150);
const DRAIN_BYTES: usize = 4096;
const MAX_DRAIN_READS: usize = 32;

/// Which device rail probes a kernel or filesystem event needs to refresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WakeKind(u8);

impl WakeKind {
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const DEVICES: Self = Self(1);
    pub(crate) const MOUNTS: Self = Self(2);
    pub(crate) const ALL: Self = Self(3);

    pub(crate) fn devices(self) -> bool {
        self.0 & Self::DEVICES.0 != 0
    }
    pub(crate) fn mounts(self) -> bool {
        self.0 & Self::MOUNTS.0 != 0
    }
    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WatchEvent {
    Armed,
    KernelOnly,
    Wake(WakeKind),
}

/// Stops the blocking poll(2) thread via eventfd on Drop without blocking the UI thread.
#[must_use = "dropping the handle stops the device watch"]
pub(crate) struct DeviceWatch {
    stop: Option<Arc<OwnedFd>>,
    #[cfg(test)]
    exited: Arc<AtomicBool>,
    #[cfg(test)]
    coverage_full_retries: Arc<AtomicUsize>,
}

impl DeviceWatch {
    #[cfg(test)]
    pub(crate) fn exit_flag(&self) -> Arc<AtomicBool> {
        self.exited.clone()
    }

    #[cfg(test)]
    pub(super) fn coverage_full_retries(&self) -> usize {
        self.coverage_full_retries.load(Ordering::Relaxed)
    }

    fn make(stop: Option<Arc<OwnedFd>>, already_exited: bool) -> Self {
        #[cfg(not(test))]
        let _ = already_exited;
        Self {
            stop,
            #[cfg(test)]
            exited: Arc::new(AtomicBool::new(already_exited)),
            #[cfg(test)]
            coverage_full_retries: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Starts the production watcher over /proc/self/mountinfo, NETLINK_KOBJECT_UEVENT, and optional inotify.
    pub(crate) fn start() -> (Self, Receiver<WatchEvent>) {
        Self::spawn(
            || {
                let mountinfo = File::open("/proc/self/mountinfo").ok().map(OwnedFd::from);
                (mountinfo, open_uevent_socket())
            },
            || Inotify::open(default_watch_dirs()),
            SETTLE,
        )
    }

    #[cfg(test)]
    pub(super) fn start_with(
        mountinfo: Option<OwnedFd>,
        uevent: Option<OwnedFd>,
        inotify: Option<Inotify>,
        settle: Duration,
    ) -> (Self, Receiver<WatchEvent>) {
        Self::start_with_capacity(mountinfo, uevent, inotify, settle, 8)
    }

    #[cfg(test)]
    pub(super) fn start_with_capacity(
        mountinfo: Option<OwnedFd>,
        uevent: Option<OwnedFd>,
        inotify: Option<Inotify>,
        settle: Duration,
        capacity: usize,
    ) -> (Self, Receiver<WatchEvent>) {
        Self::spawn_with_capacity(
            move || (mountinfo, uevent),
            move || inotify,
            settle,
            capacity,
        )
    }

    fn spawn(
        open_kernel: impl FnOnce() -> (Option<OwnedFd>, Option<OwnedFd>) + Send + 'static,
        open_inotify: impl FnOnce() -> Option<Inotify> + Send + 'static,
        settle: Duration,
    ) -> (Self, Receiver<WatchEvent>) {
        Self::spawn_with_capacity(open_kernel, open_inotify, settle, 8)
    }

    fn spawn_with_capacity(
        open_kernel: impl FnOnce() -> (Option<OwnedFd>, Option<OwnedFd>) + Send + 'static,
        open_inotify: impl FnOnce() -> Option<Inotify> + Send + 'static,
        settle: Duration,
        capacity: usize,
    ) -> (Self, Receiver<WatchEvent>) {
        let (tx, rx) = async_channel::bounded(capacity);
        let Some(stop) = open_stop().map(Arc::new) else {
            return (Self::make(None, true), rx);
        };
        let handle = Self::make(Some(stop.clone()), false);
        #[cfg(test)]
        let exited_thread = handle.exited.clone();
        #[cfg(test)]
        let retries_thread = handle.coverage_full_retries.clone();
        let _spawned = thread::Builder::new()
            .name("flea-device-watch".into())
            .spawn(move || {
                match open_kernel() {
                    (Some(mountinfo), Some(uevent)) => {
                        run_watch(
                            stop,
                            mountinfo,
                            uevent,
                            open_inotify(),
                            settle,
                            tx,
                            #[cfg(test)]
                            &retries_thread,
                        );
                    }
                    _ => {
                        drop(tx);
                    }
                }
                #[cfg(test)]
                exited_thread.store(true, Ordering::Release);
            });
        #[cfg(test)]
        if _spawned.is_err() {
            handle.exited.store(true, Ordering::Release);
        }
        (handle, rx)
    }
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            signal_stop(stop);
        }
    }
}

fn default_watch_dirs() -> Vec<PathBuf> {
    let env_path = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut dirs = Vec::new();
    if let Some(runtime) = env_path("XDG_RUNTIME_DIR") {
        dirs.push(runtime.join("gvfs"));
    }
    let config =
        env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|h| h.join(".config")));
    if let Some(config) = config {
        dirs.push(config.join("gtk-3.0"));
    }
    dirs
}

fn coverage_event(inotify: &Option<Inotify>) -> WatchEvent {
    if inotify.as_ref().is_some_and(Inotify::is_complete) {
        WatchEvent::Armed
    } else {
        WatchEvent::KernelOnly
    }
}

fn run_watch(
    stop: Arc<OwnedFd>,
    mountinfo: OwnedFd,
    uevent: OwnedFd,
    mut inotify: Option<Inotify>,
    settle: Duration,
    events: Sender<WatchEvent>,
    #[cfg(test)] coverage_full_retries: &AtomicUsize,
) {
    let mut coverage = coverage_event(&inotify);
    if events.try_send(coverage).is_err() {
        return;
    }
    let stop_fd = stop.as_raw_fd();
    let mount_fd = mountinfo.as_raw_fd();
    let uevent_fd = uevent.as_raw_fd();
    let (mut pending, mut deadline, mut max_deadline) = (WakeKind::NONE, None::<Instant>, None);
    let (mut coverage_dirty, mut coverage_retry) = (false, None::<Instant>);
    let mut buf = [0u8; DRAIN_BYTES];
    loop {
        let now = Instant::now();
        if coverage_dirty && coverage_retry.is_none_or(|until| now >= until) {
            match events.try_send(coverage) {
                Ok(()) => (coverage_dirty, coverage_retry) = (false, None),
                Err(TrySendError::Closed(_)) => return,
                Err(TrySendError::Full(_)) => {
                    coverage_retry = Some(now + settle);
                    #[cfg(test)]
                    coverage_full_retries.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if !pending.is_empty() && deadline.is_some_and(|until| now >= until) {
            match events.try_send(WatchEvent::Wake(pending)) {
                Ok(()) => (pending, deadline, max_deadline) = (WakeKind::NONE, None, None),
                Err(TrySendError::Closed(_)) => return,
                Err(TrySendError::Full(_)) => {
                    deadline = Some(now + settle);
                    max_deadline = deadline;
                }
            }
        } else if pending.is_empty() {
            deadline = None;
            max_deadline = None;
        }
        let next_wake = deadline.into_iter().chain(coverage_retry).min();
        let timeout_ms = next_wake.map_or(-1, |until| {
            let millis = until.saturating_duration_since(now).as_millis().max(1);
            c_int::try_from(millis).unwrap_or(c_int::MAX)
        });
        let mut fds = [
            PollFd::new(stop_fd, POLLIN),
            PollFd::new(mount_fd, POLLPRI),
            PollFd::new(uevent_fd, POLLIN),
            PollFd::new(inotify.as_ref().map_or(-1, Inotify::raw_fd), POLLIN),
        ];
        match poll_ready(&mut fds, timeout_ms) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
            Ok(()) => {}
        }
        let [stop, mount, udev, dirs] = fds.map(|fd| fd.revents);
        if stop != 0 || (mount | udev) & (POLLNVAL | POLLHUP) != 0 {
            return;
        }
        let mut got = WakeKind::NONE;
        if mount & (POLLPRI | POLLERR) != 0 {
            got = WakeKind::ALL;
            if let Some(inotify) = &mut inotify {
                inotify.rearm();
            }
        }
        if udev & (POLLIN | POLLERR) != 0 {
            let Some(kind) = drain_uevents(uevent_fd, &mut buf) else {
                return;
            };
            got = got.union(kind);
        }
        if dirs & (POLLNVAL | POLLHUP | POLLERR) != 0 {
            inotify = None;
        } else if dirs & POLLIN != 0
            && let Some(watch) = &mut inotify
        {
            match watch.drain(&mut buf) {
                Ok(true) => got = got.union(WakeKind::MOUNTS),
                Ok(false) => {}
                Err(_) => inotify = None,
            }
        }
        let next_coverage = coverage_event(&inotify);
        if next_coverage != coverage {
            coverage = next_coverage;
            coverage_dirty = true;
            coverage_retry = None;
        }
        if !got.is_empty() {
            pending = pending.union(got);
            let now = Instant::now();
            let cap = *max_deadline.get_or_insert(now + settle.saturating_mul(2));
            deadline = Some((now + settle).min(cap));
        }
    }
}
