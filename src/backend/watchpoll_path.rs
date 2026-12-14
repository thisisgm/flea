use crate::backend::{
    inotifyburst::each_named,
    watch::{
        IN_CLOEXEC, IN_CREATE, IN_DELETE, IN_DELETE_SELF, IN_DONT_FOLLOW, IN_IGNORED,
        IN_MOVED_FROM, IN_MOVED_TO, IN_MOVE_SELF, IN_NONBLOCK, IN_ONLYDIR, IN_Q_OVERFLOW,
    },
};
use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, c_int, CString, OsStr, OsString},
    fs::File,
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::ffi::OsStrExt,
    },
    path::Path,
};

// SAFETY: The declarations match the Linux libc inotify ABI.
unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
}

const POLLIN: i16 = 1;
const STRUCTURAL: u32 = IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF
    | IN_ONLYDIR
    | IN_DONT_FOLLOW;
const MAX_DRAIN_READS: usize = 16;
// Batch inotify reads while leaving room for a maximum-length filename.
const INOTIFY_READ_BYTES: usize = 4096;
const INVALIDATED: u32 = IN_Q_OVERFLOW | IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED;

pub(in crate::backend) struct PathWatch {
    file: File,
    names: HashMap<i32, HashSet<OsString>>,
}

impl PathWatch {
    pub(in crate::backend) fn open() -> io::Result<Self> {
        // SAFETY: inotify_init1 takes only flags and returns a new descriptor on success.
        let fd = unsafe { inotify_init1(IN_CLOEXEC | IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            // SAFETY: fd is the fresh, nonnegative inotify descriptor and ownership transfers here.
            file: unsafe { File::from_raw_fd(fd) },
            names: HashMap::new(),
        })
    }

    pub(in crate::backend) fn arm_component(&mut self, path: &Path) -> io::Result<()> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let parent = CString::new(parent.as_os_str().as_bytes())?;
        // SAFETY: self owns the live inotify fd and parent is NUL-terminated and valid for the call.
        let wd = unsafe { inotify_add_watch(self.fd(), parent.as_ptr(), STRUCTURAL) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        self.names.entry(wd).or_default().insert(name.to_owned());
        Ok(())
    }

    pub(super) fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    pub(super) fn changed(&self, events: i16) -> bool {
        if events & !POLLIN != 0 {
            return true;
        }
        if events & POLLIN == 0 {
            return false;
        }
        let mut bytes = [0; INOTIFY_READ_BYTES];
        let mut file = &self.file;
        for _ in 0..MAX_DRAIN_READS {
            match file.read(&mut bytes) {
                Ok(0) => return true,
                Ok(n) if self.matches(&bytes[..n]) => return true,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return error.kind() != io::ErrorKind::WouldBlock,
            }
        }
        false
    }

    fn matches(&self, bytes: &[u8]) -> bool {
        let mut matched = false;
        each_named(bytes, |wd, mask, name| {
            matched |= mask & INVALIDATED != 0
                || self
                    .names
                    .get(&wd)
                    .is_some_and(|names| names.contains(OsStr::from_bytes(name)));
        });
        matched
    }
}
