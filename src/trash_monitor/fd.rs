use std::ffi::{c_char, c_int, c_long, c_short, c_uint, c_void, CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn eventfd(value: c_uint, flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, len: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, len: usize) -> isize;
    fn syscall(number: c_long, ...) -> c_long;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

const O_CLOEXEC: c_int = 0o2000000;
const O_PATH: c_int = 0o10000000;
const AT_FDCWD: c_int = -100;
const SYS_OPENAT2: c_long = 437;
const RESOLVE_NO_XDEV: u64 = 1;
const RESOLVE_NO_SYMLINKS: u64 = 4;
pub(super) const ELOOP: i32 = 40;
pub(super) const POLLIN: i16 = 1;
pub(super) const POLLPRI: i16 = 2;
pub(super) const POLLERR: i16 = 8;
pub(super) const POLLHUP: i16 = 16;
pub(super) const POLLNVAL: i16 = 32;
pub(super) const IN_ATTRIB: u32 = 1 << 2;
pub(super) const IN_MOVED_FROM: u32 = 1 << 6;
pub(super) const IN_MOVED_TO: u32 = 1 << 7;
pub(super) const IN_CREATE: u32 = 1 << 8;
pub(super) const IN_DELETE: u32 = 1 << 9;
pub(super) const IN_DELETE_SELF: u32 = 1 << 10;
pub(super) const IN_MOVE_SELF: u32 = 1 << 11;
pub(super) const IN_UNMOUNT: u32 = 1 << 13;
pub(super) const IN_Q_OVERFLOW: u32 = 1 << 14;
pub(super) const IN_IGNORED: u32 = 1 << 15;
pub(super) const IN_ONLYDIR: u32 = 1 << 24;
pub(super) const IN_MASK_ADD: u32 = 1 << 29;

const FLAGS: c_int = crate::oflags::O_NONBLOCK | O_CLOEXEC;

fn owned(fd: RawFd) -> io::Result<OwnedFd> {
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Each caller transfers a newly opened and uniquely owned descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(super) fn inotify() -> io::Result<OwnedFd> {
    // SAFETY: The flags are valid and any returned descriptor is newly owned.
    owned(unsafe { inotify_init1(FLAGS) })
}

pub(super) fn event() -> io::Result<OwnedFd> {
    // SAFETY: The flags are valid and any returned descriptor is newly owned.
    owned(unsafe { eventfd(0, FLAGS) })
}

pub(super) fn signal(stop: &OwnedFd) {
    let one = 1u64;
    loop {
        // SAFETY: stop is a live eventfd and one supplies the full eight-byte write buffer.
        let result = unsafe { write(stop.as_raw_fd(), (&raw const one).cast(), size_of::<u64>()) };
        if result >= 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

pub(super) fn watch(inotify: &OwnedFd, dir: &File, flags: u32) -> io::Result<i32> {
    let path = CString::new(dir_path(dir).as_os_str().as_bytes())?;
    // SAFETY: inotify and dir are live and path is NUL-terminated for the duration of the call.
    let wd = unsafe { inotify_add_watch(inotify.as_raw_fd(), path.as_ptr(), flags | IN_MASK_ADD) };
    if wd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(wd)
}

pub(super) fn dir_path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

#[repr(C)]
struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
}

// Pin the checked directory across validation, watch registration, and enumeration.
pub(super) fn directory(
    parent: Option<&File>,
    path: &OsStr,
    cross_mount: bool,
) -> io::Result<File> {
    let path = CString::new(path.as_bytes())?;
    let parent = parent.map_or(AT_FDCWD, AsRawFd::as_raw_fd);
    let mut resolve = RESOLVE_NO_SYMLINKS;
    if !cross_mount {
        resolve |= RESOLVE_NO_XDEV;
    }
    let how = OpenHow {
        flags: (O_PATH | crate::oflags::O_DIRECTORY | O_CLOEXEC) as u64,
        mode: 0,
        resolve,
    };
    // SAFETY: parent is live or AT_FDCWD, path is NUL-terminated, and how supplies the initialized kernel ABI struct.
    let fd = unsafe {
        syscall(
            SYS_OPENAT2,
            parent as c_long,
            path.as_ptr(),
            &raw const how,
            size_of::<OpenHow>(),
        )
    };
    owned(fd as RawFd).map(File::from)
}

pub(super) fn ready(
    inotify: &OwnedFd,
    stop: &OwnedFd,
    mounts: &File,
    deadline: Option<Instant>,
) -> io::Result<[i16; 3]> {
    let mut fds = [
        PollFd {
            fd: inotify.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: stop.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: mounts.as_raw_fd(),
            events: POLLPRI | POLLERR,
            revents: 0,
        },
    ];
    loop {
        let timeout = deadline.map_or(-1, |at| {
            let remaining = at.saturating_duration_since(Instant::now());
            remaining
                .as_nanos()
                .div_ceil(Duration::from_millis(1).as_nanos()) as i32
        });
        // SAFETY: All descriptors are live and fds points to the three initialized pollfd entries.
        if unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout) } >= 0 {
            return Ok(fds.map(|fd| fd.revents));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

pub(super) fn events(inotify: &OwnedFd, bytes: &mut [u8]) -> io::Result<usize> {
    loop {
        // SAFETY: inotify is live and bytes supplies a writable buffer of exactly the passed length.
        let size = unsafe { read(inotify.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
        if size >= 0 {
            return Ok(size as usize);
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => continue,
            io::ErrorKind::WouldBlock => return Ok(0),
            _ => return Err(error),
        }
    }
}

#[cfg(test)]
const _: () = {
    assert!(size_of::<PollFd>() == size_of::<libc::pollfd>());
    assert!(align_of::<PollFd>() == align_of::<libc::pollfd>());
    assert!(FLAGS == libc::IN_NONBLOCK | libc::IN_CLOEXEC);
    assert!(FLAGS == libc::EFD_NONBLOCK | libc::EFD_CLOEXEC);
    assert!(O_PATH == libc::O_PATH);
    assert!(AT_FDCWD == libc::AT_FDCWD);
    assert!(SYS_OPENAT2 == libc::SYS_openat2);
    assert!(RESOLVE_NO_XDEV == libc::RESOLVE_NO_XDEV);
    assert!(RESOLVE_NO_SYMLINKS == libc::RESOLVE_NO_SYMLINKS);
    assert!(ELOOP == libc::ELOOP);
    assert!(POLLIN == libc::POLLIN);
    assert!(POLLPRI == libc::POLLPRI);
    assert!(POLLERR == libc::POLLERR);
    assert!(POLLHUP == libc::POLLHUP);
    assert!(POLLNVAL == libc::POLLNVAL);
    assert!(IN_ATTRIB == libc::IN_ATTRIB);
    assert!(IN_MOVED_FROM == libc::IN_MOVED_FROM);
    assert!(IN_MOVED_TO == libc::IN_MOVED_TO);
    assert!(IN_CREATE == libc::IN_CREATE);
    assert!(IN_DELETE == libc::IN_DELETE);
    assert!(IN_DELETE_SELF == libc::IN_DELETE_SELF);
    assert!(IN_MOVE_SELF == libc::IN_MOVE_SELF);
    assert!(IN_UNMOUNT == libc::IN_UNMOUNT);
    assert!(IN_Q_OVERFLOW == libc::IN_Q_OVERFLOW);
    assert!(IN_IGNORED == libc::IN_IGNORED);
    assert!(IN_ONLYDIR == libc::IN_ONLYDIR);
    assert!(IN_MASK_ADD == libc::IN_MASK_ADD);
};
