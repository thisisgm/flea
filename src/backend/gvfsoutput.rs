// Gio creates its own file. Verify the name's lifetime before accepting its output.
use crate::backend::{inotifyburst, regfile, watch};
use crate::oflags::O_NOFOLLOW;
use std::ffi::CString;
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::Path;

pub(super) const LEAF: &str = "part";

const ARRIVED: u32 = watch::IN_CREATE | watch::IN_MOVED_TO;
const DEPARTED: u32 = watch::IN_DELETE | watch::IN_MOVED_FROM;
const LOST: u32 = watch::IN_Q_OVERFLOW | watch::IN_IGNORED | watch::IN_UNMOUNT;

pub(super) struct Watch(File);

impl Watch {
    pub(super) fn new(held: &File, dir: &Path) -> io::Result<Self> {
        let meta = held.metadata()?;
        if meta.uid() != crate::runid::caller_uid() || meta.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let name = CString::new(dir.as_os_str().as_bytes())?;
        // SAFETY: the flags request a nonblocking descriptor closed across exec.
        let fd = unsafe { libc::inotify_init1(watch::IN_CLOEXEC | watch::IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the successful call returned a fresh descriptor.
        let file = unsafe { File::from_raw_fd(fd) };
        // SAFETY: the descriptor and C string are live for the duration of the call.
        let wd = unsafe { libc::inotify_add_watch(file.as_raw_fd(), name.as_ptr(), ARRIVED | DEPARTED | watch::IN_ONLYDIR) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(file))
    }

    pub(super) fn bind(mut self, at: &Path) -> io::Result<(File, Metadata)> {
        let (file, meta) = regfile::open_if_regular_with_meta(at, O_NOFOLLOW)?;
        // Open first so a swap before this open also appears in the events we verify.
        let mut buf = [0; watch::BUF];
        let (mut created, mut changed) = (false, false);
        loop {
            let read = match self.0.read(&mut buf) {
                Ok(read) if read > 0 => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && created => break,
                Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
                _ => return Err(unproven()),
            };
            inotifyburst::each_named(&buf[..read], |_, mask, name| {
                if mask & LOST != 0 || name == LEAF.as_bytes() && (mask & DEPARTED != 0 || created) {
                    changed = true;
                } else if name == LEAF.as_bytes() && mask & ARRIVED != 0 {
                    created = true;
                }
            });
            if changed {
                return Err(unproven());
            }
        }
        Ok((file.into_inner(), meta))
    }
}

fn unproven() -> io::Error {
    io::Error::other("the download file could not be verified")
}
