//! A private inotify watch on one local folder that answers whether anything in it changed since it was armed.
use crate::backend::{
    child::{poll, PollFd},
    statx,
    watch::{
        IN_ATTRIB, IN_CLOEXEC, IN_CLOSE_WRITE, IN_CREATE, IN_DELETE, IN_DELETE_SELF, IN_MODIFY,
        IN_MOVED_FROM, IN_MOVED_TO, IN_MOVE_SELF, IN_NONBLOCK, IN_ONLYDIR,
    },
};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;

const POLLIN: i16 = 1;

// SAFETY: these are the libc signatures in inotify(7).
unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, path: *const std::ffi::c_char, mask: u32) -> i32;
}

#[derive(Debug)]
pub(in crate::backend) struct FolderWatch {
    events: OwnedFd,
    identity: (u64, u64),
}

impl FolderWatch {
    // Arm this before the read it vouches for, so no change falls between them.
    pub(in crate::backend) fn arm(path: &Path) -> Option<Self> {
        if crate::backend::gvfslist::is_gvfs(path) {
            return None;
        }
        let identity = identity(path)?;
        // SAFETY: Both flags are valid Linux inotify flags. The negative return value is checked below.
        let fd = unsafe { inotify_init1(IN_CLOEXEC | IN_NONBLOCK) };
        if fd < 0 {
            return None;
        }
        // SAFETY: inotify_init1 returned this open fd (fd >= 0). OwnedFd takes sole ownership.
        let events = unsafe { OwnedFd::from_raw_fd(fd) };
        let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
        // Keep events queued, including overflow, so an unread change cannot race the pane's watch pump.
        let mask = IN_ATTRIB
            | IN_MODIFY
            | IN_CLOSE_WRITE
            | IN_CREATE
            | IN_DELETE
            | IN_DELETE_SELF
            | IN_MOVED_FROM
            | IN_MOVED_TO
            | IN_MOVE_SELF
            | IN_ONLYDIR;
        // SAFETY: events owns the open fd and path is a NUL-terminated C string alive for the call.
        if unsafe { inotify_add_watch(events.as_raw_fd(), path.as_ptr(), mask) } < 0 {
            return None;
        }
        Some(Self { events, identity })
    }

    // The path still names the armed folder and no event waits.
    pub(in crate::backend) fn unchanged(&self, path: &Path) -> bool {
        if identity(path) != Some(self.identity) {
            return false;
        }
        let mut watch = PollFd {
            fd: self.events.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: &mut watch points to one initialized PollFd that poll may read and write (nfds = 1).
        unsafe { poll(&mut watch, 1, 0) == 0 }
    }

    pub(in crate::backend) fn device(&self) -> u64 {
        self.identity.0
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    statx::target(path).map(|stat| (stat.dev, stat.ino))
}
