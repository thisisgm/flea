//! Linux polling, stop signaling and udev multicast for the device watch.
use super::{WakeKind, MAX_DRAIN_READS};
use std::{
    ffi::{c_int, c_uint, c_void},
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

// SAFETY: The declarations match the Linux C ABI, including pollfd and socklen_t.
unsafe extern "C" {
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
    fn eventfd(initval: c_uint, flags: c_int) -> c_int;
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn bind(fd: c_int, addr: *const c_void, len: u32) -> c_int;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
}

#[repr(C)]
pub(super) struct PollFd {
    fd: c_int,
    events: i16,
    pub(super) revents: i16,
}

impl PollFd {
    pub(super) fn new(fd: c_int, events: i16) -> Self {
        Self {
            fd,
            events,
            revents: 0,
        }
    }
}

#[repr(C)]
struct SockAddrNl {
    nl_family: u16,
    nl_pad: u16,
    nl_pid: u32,
    nl_groups: u32,
}

pub(super) const O_CLOEXEC: c_int = 0o2_000_000;
pub(super) const NONBLOCK: c_int = 0o4000;
const AF_NETLINK: c_int = 16;
const SOCK_DGRAM: c_int = 2;
const NETLINK_KOBJECT_UEVENT: c_int = 15;
const UEVENT_GROUP_UDEV: u32 = 2;
const ENOBUFS: c_int = 105;
const MSG_TRUNC: c_int = 0x20;
pub(super) const POLLIN: i16 = 0x0001;
pub(super) const POLLPRI: i16 = 0x0002;
pub(super) const POLLERR: i16 = 0x0008;
pub(super) const POLLHUP: i16 = 0x0010;
pub(super) const POLLNVAL: i16 = 0x0020;

pub(super) fn poll_ready(fds: &mut [PollFd], timeout: c_int) -> io::Result<()> {
    // SAFETY: The mutable slice covers every pollfd and PollFd matches the C layout.
    if unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn open_stop() -> Option<OwnedFd> {
    // SAFETY: eventfd takes only a valid initial count and flag values.
    let fd = unsafe { eventfd(0, NONBLOCK | O_CLOEXEC) };
    (fd >= 0).then(|| {
        // SAFETY: A successful eventfd returns a fresh descriptor owned by the caller.
        unsafe { OwnedFd::from_raw_fd(fd) }
    })
}

pub(super) fn signal_stop(stop: &OwnedFd) {
    // The stop descriptor only needs to become readable; the poll loop can exit without a read.
    let one = 1u64;
    // SAFETY: stop stays open and one provides the eight initialized bytes eventfd reads.
    while unsafe { write(stop.as_raw_fd(), (&raw const one).cast(), size_of::<u64>()) } < 0 {
        if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

pub(super) fn open_uevent_socket() -> Option<OwnedFd> {
    let flags = SOCK_DGRAM | NONBLOCK | O_CLOEXEC;
    // SAFETY: socket takes only a valid Linux domain, type, flags and protocol.
    let fd = unsafe { socket(AF_NETLINK, flags, NETLINK_KOBJECT_UEVENT) };
    let owned = (fd >= 0).then(|| {
        // SAFETY: A successful socket call returns a fresh descriptor owned by the caller.
        unsafe { OwnedFd::from_raw_fd(fd) }
    })?;
    let addr = SockAddrNl {
        nl_family: AF_NETLINK as u16,
        nl_pad: 0,
        nl_pid: 0,
        nl_groups: UEVENT_GROUP_UDEV,
    };
    let len = size_of::<SockAddrNl>() as u32;
    // SAFETY: owned stays open and addr is an initialized C sockaddr_nl of exactly len bytes.
    let rc = unsafe { bind(owned.as_raw_fd(), (&raw const addr).cast(), len) };
    (rc == 0).then_some(owned)
}

// The libudev monitor header carries a network-order magic and native-order property offsets.
// Sample input: libudev\0, magic feedcafe, property offset 40, length 27, ACTION=add\0SUBSYSTEM=block\0.
fn uevent_fields(bytes: &[u8]) -> Option<&[u8]> {
    const HEADER: usize = 40;
    const MAGIC: u32 = 0xfeedcafe;
    let header = bytes.get(..HEADER)?;
    if !header.starts_with(b"libudev\0") || header[8..12] != MAGIC.to_be_bytes() {
        return None;
    }
    let offset = u32::from_ne_bytes(header[16..20].try_into().ok()?) as usize;
    let len = u32::from_ne_bytes(header[20..24].try_into().ok()?) as usize;
    if offset < HEADER {
        return None;
    }
    bytes.get(offset..offset.checked_add(len)?)
}

// Sample input: libudev\0...ACTION=add\0SUBSYSTEM=block\0DEVNAME=sdb1\0 (40-byte header).
pub(crate) fn parse_uevent(bytes: &[u8]) -> WakeKind {
    let Some(fields) = uevent_fields(bytes) else {
        return WakeKind::NONE;
    };
    let (mut subsystem, mut action) = (None, None);
    for field in fields.split(|&byte| byte == 0) {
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

pub(super) fn drain_uevents(fd: c_int, buf: &mut [u8]) -> Option<WakeKind> {
    let mut kind = WakeKind::NONE;
    for _ in 0..MAX_DRAIN_READS {
        // SAFETY: buf is writable for buf.len() bytes, even when MSG_TRUNC reports a larger datagram.
        let n = unsafe { recv(fd, buf.as_mut_ptr().cast(), buf.len(), MSG_TRUNC) };
        if n > 0 {
            let event = buf.get(..n as usize).map_or(WakeKind::ALL, parse_uevent);
            kind = kind.union(event);
        } else if n < 0 {
            let error = io::Error::last_os_error();
            match error.kind() {
                io::ErrorKind::Interrupted => continue,
                io::ErrorKind::WouldBlock => break,
                _ => {
                    return if error.raw_os_error() == Some(ENOBUFS) {
                        Some(WakeKind::ALL)
                    } else {
                        None
                    };
                }
            }
        } else {
            return None;
        }
    }
    Some(kind)
}
