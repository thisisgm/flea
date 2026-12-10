//! Event-driven device and mount wake thread over mountinfo POLLPRI, netlink uevents, and runtime inotify.
use async_channel::Receiver;
use std::{
    ffi::{c_char, c_int, c_uint, c_void, CString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
    fn eventfd(initval: c_uint, flags: c_int) -> c_int;
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn bind(fd: c_int, addr: *const c_void, len: u32) -> c_int;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct SockAddrNl {
    nl_family: u16,
    nl_pad: u16,
    nl_pid: u32,
    nl_groups: u32,
}

const O_RDONLY: c_int = 0;
const O_CLOEXEC: c_int = 0o2_000_000;
const NONBLOCK: c_int = 0o4000;
const AF_NETLINK: c_int = 16;
const SOCK_DGRAM: c_int = 2;
const NETLINK_KOBJECT_UEVENT: c_int = 15;
const UEVENT_GROUP_KERNEL: u32 = 1;
const POLLIN: i16 = 0x0001;
const POLLPRI: i16 = 0x0002;
const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const POLLNVAL: i16 = 0x0020;
const IN_IGNORED: u32 = 0x8000;
const IN_WATCH_MASK: u32 = 0x0002 | 0x0008 | 0x0040 | 0x0080 | 0x0100 | 0x0200 | 0x0400 | 0x0800;
const DRAIN_BYTES: usize = 4096;
const MAX_DRAIN_READS: usize = 32;
pub(crate) const SETTLE: Duration = Duration::from_millis(150);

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

/// Stops the blocking poll(2) thread via eventfd on Drop without blocking the UI thread.
#[must_use = "dropping the handle stops the device watch"]
pub(crate) struct DeviceWatch {
    stop: Option<Arc<OwnedFd>>,
    armed: bool,
    #[cfg(test)]
    exited: Arc<AtomicBool>,
}

impl DeviceWatch {
    pub(crate) fn armed(&self) -> bool {
        self.armed
    }

    #[cfg(test)]
    pub(crate) fn exit_flag(&self) -> Arc<AtomicBool> {
        self.exited.clone()
    }

    fn make(stop: Option<Arc<OwnedFd>>, armed: bool, already_exited: bool) -> Self {
        #[cfg(not(test))]
        let _ = already_exited;
        Self {
            stop,
            armed,
            #[cfg(test)]
            exited: Arc::new(AtomicBool::new(already_exited)),
        }
    }

    /// Starts the production watcher over /proc/self/mountinfo, NETLINK_KOBJECT_UEVENT, and optional inotify.
    pub(crate) fn start() -> (Self, Receiver<WakeKind>) {
        let mountinfo = open_mountinfo(Path::new("/proc/self/mountinfo"));
        let uevent = open_uevent_socket();
        let inotify = open_inotify(&default_watch_dirs());
        let armed = mountinfo.is_some() && uevent.is_some();
        Self::start_with(mountinfo, uevent, inotify, armed, SETTLE)
    }

    pub(crate) fn start_with(
        mountinfo: Option<OwnedFd>,
        uevent: Option<OwnedFd>,
        inotify: Option<OwnedFd>,
        armed: bool,
        settle: Duration,
    ) -> (Self, Receiver<WakeKind>) {
        let (tx, rx) = async_channel::bounded(8);
        let stop_raw = unsafe { eventfd(0, NONBLOCK | O_CLOEXEC) };
        if stop_raw < 0 {
            return (Self::make(None, false, true), rx);
        }
        let stop = Arc::new(unsafe { OwnedFd::from_raw_fd(stop_raw) });
        if mountinfo.is_none() && uevent.is_none() && inotify.is_none() {
            return (Self::make(Some(stop), false, true), rx);
        }
        let mut handle = Self::make(Some(stop.clone()), armed, false);
        #[cfg(test)]
        let exited_thread = handle.exited.clone();
        let spawned = thread::Builder::new()
            .name("flea-device-watch".into())
            .spawn(move || {
                run_watch(stop, mountinfo, uevent, inotify, settle, |kind| {
                    !matches!(
                        tx.try_send(kind),
                        Err(async_channel::TrySendError::Closed(_))
                    )
                });
                #[cfg(test)]
                exited_thread.store(true, Ordering::Release);
            });
        if spawned.is_err() {
            handle.armed = false;
            #[cfg(test)]
            handle.exited.store(true, Ordering::Release);
        }
        (handle, rx)
    }
}

impl Drop for DeviceWatch {
    fn drop(&mut self) {
        let Some(stop) = &self.stop else {
            return;
        };
        let one = 1u64;
        while unsafe { write(stop.as_raw_fd(), (&raw const one).cast(), size_of::<u64>()) } < 0 {
            if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                break;
            }
        }
    }
}

fn open_mountinfo(path: &Path) -> Option<OwnedFd> {
    let raw_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { open(raw_path.as_ptr(), O_RDONLY | O_CLOEXEC) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_uevent_socket() -> Option<OwnedFd> {
    let flags = SOCK_DGRAM | NONBLOCK | O_CLOEXEC;
    let fd = unsafe { socket(AF_NETLINK, flags, NETLINK_KOBJECT_UEVENT) };
    let owned = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
    let addr = SockAddrNl {
        nl_family: AF_NETLINK as u16,
        nl_pad: 0,
        nl_pid: 0,
        nl_groups: UEVENT_GROUP_KERNEL,
    };
    let len = size_of::<SockAddrNl>() as u32;
    let rc = unsafe { bind(owned.as_raw_fd(), (&raw const addr).cast(), len) };
    (rc == 0).then_some(owned)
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

pub(crate) fn open_inotify(dirs: &[PathBuf]) -> Option<OwnedFd> {
    let fd = unsafe { inotify_init1(NONBLOCK | O_CLOEXEC) };
    let owned = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
    let mut added = false;
    for dir in dirs {
        if let Ok(raw) = CString::new(dir.as_os_str().as_bytes()) {
            added |=
                unsafe { inotify_add_watch(owned.as_raw_fd(), raw.as_ptr(), IN_WATCH_MASK) } >= 0;
        }
    }
    added.then_some(owned)
}

// Sample input: b"add@/devices/pci0000:00/block/sdb1\0ACTION=add\0SUBSYSTEM=block\0DEVNAME=sdb1\0".
pub(crate) fn parse_uevent(bytes: &[u8]) -> WakeKind {
    let (mut subsystem, mut action) = (None, None);
    for field in bytes.split(|&byte| byte == 0) {
        if let Some(value) = field.strip_prefix(b"SUBSYSTEM=") {
            subsystem = Some(value);
        } else if let Some(value) = field.strip_prefix(b"ACTION=") {
            action = Some(value);
        }
    }
    if matches!(action, Some(b"bind" | b"unbind")) {
        return WakeKind::NONE;
    }
    match subsystem {
        Some(b"block" | b"scsi" | b"mmc" | b"usb" | b"usb_device") => WakeKind::ALL,
        _ => WakeKind::NONE,
    }
}

fn drain_uevents(fd: c_int, buf: &mut [u8]) -> (WakeKind, bool) {
    let mut kind = WakeKind::NONE;
    for _ in 0..MAX_DRAIN_READS {
        let n = unsafe { recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n > 0 {
            kind = kind.union(parse_uevent(&buf[..n as usize]));
        } else if n < 0 {
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => break,
                _ => {
                    kind = WakeKind::ALL;
                    break;
                }
            }
        } else {
            return (kind, true);
        }
    }
    (kind, false)
}

// Sample input: 16-byte Linux inotify_event header (wd, mask, cookie, len) followed by len name bytes.
fn has_inotify_change(mut bytes: &[u8]) -> bool {
    const HEADER: usize = 16;
    while let Some(header) = bytes.get(..HEADER) {
        let mask = u32::from_ne_bytes([header[4], header[5], header[6], header[7]]);
        let len = u32::from_ne_bytes([header[12], header[13], header[14], header[15]]) as usize;
        if bytes.len() < HEADER + len {
            break;
        }
        if mask & IN_IGNORED == 0 {
            return true;
        }
        bytes = &bytes[HEADER + len..];
    }
    false
}

fn drain_inotify(fd: c_int, buf: &mut [u8]) -> WakeKind {
    let mut changed = false;
    for _ in 0..MAX_DRAIN_READS {
        let n = unsafe { read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        let Ok(n @ 1..) = usize::try_from(n) else {
            break;
        };
        changed |= has_inotify_change(&buf[..n]);
    }
    if changed {
        WakeKind::MOUNTS
    } else {
        WakeKind::NONE
    }
}

fn pfd(fd: c_int, events: i16) -> PollFd {
    PollFd {
        fd,
        events,
        revents: 0,
    }
}

fn run_watch(
    stop: Arc<OwnedFd>,
    mountinfo: Option<OwnedFd>,
    uevent: Option<OwnedFd>,
    inotify: Option<OwnedFd>,
    settle: Duration,
    mut on_wake: impl FnMut(WakeKind) -> bool,
) {
    let stop_fd = stop.as_raw_fd();
    let mut mount_fd = mountinfo.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let mut uevent_fd = uevent.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let mut inotify_fd = inotify.as_ref().map_or(-1, AsRawFd::as_raw_fd);
    let (mut pending, mut deadline, mut max_deadline) = (WakeKind::NONE, None::<Instant>, None);
    let mut buf = [0u8; DRAIN_BYTES];
    while mount_fd >= 0 || uevent_fd >= 0 || inotify_fd >= 0 || !pending.is_empty() {
        let timeout_ms = match deadline {
            Some(until) => {
                let now = Instant::now();
                if now >= until {
                    if !pending.is_empty() && !on_wake(pending) {
                        return;
                    }
                    (pending, deadline, max_deadline) = (WakeKind::NONE, None, None);
                    continue;
                }
                c_int::try_from(until.saturating_duration_since(now).as_millis().max(1))
                    .unwrap_or(c_int::MAX)
            }
            None => -1,
        };
        let mut fds = [
            pfd(stop_fd, POLLIN),
            pfd(mount_fd, POLLPRI),
            pfd(uevent_fd, POLLIN),
            pfd(inotify_fd, POLLIN),
        ];
        let ready = unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout_ms) };
        if fds[0].revents != 0 {
            return;
        }
        if ready < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        let mut got = WakeKind::NONE;
        if fds[1].revents & POLLNVAL != 0 {
            mount_fd = -1;
        } else if fds[1].revents & (POLLPRI | POLLERR) != 0 {
            got = got.union(WakeKind::ALL);
        }
        if fds[2].revents & POLLNVAL != 0 {
            uevent_fd = -1;
        } else if fds[2].revents & (POLLIN | POLLERR) != 0 {
            let (kind, closed) = drain_uevents(uevent_fd, &mut buf);
            got = got.union(kind);
            if closed {
                uevent_fd = -1;
            }
        } else if fds[2].revents & POLLHUP != 0 {
            uevent_fd = -1;
        }
        if fds[3].revents & (POLLNVAL | POLLHUP) != 0 {
            inotify_fd = -1;
        } else if fds[3].revents & POLLIN != 0 {
            got = got.union(drain_inotify(inotify_fd, &mut buf));
        }
        if !got.is_empty() {
            pending = pending.union(got);
            let now = Instant::now();
            let cap = *max_deadline.get_or_insert(now + settle.saturating_mul(2));
            deadline = Some((now + settle).min(cap));
        }
    }
}
