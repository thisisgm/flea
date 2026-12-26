use crate::backend::{copyread::FUSE_MAGIC, durable, extclass};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

pub(super) const SLICE_BYTES: usize = 8 * 1024 * 1024;
// Dirty local files up to 64 KiB stream instead of cloning, avoiding synchronous source writeback.
pub(super) const DIRTY_STREAM_MAX: u64 = 64 * 1024;
// cachestat(2), Linux 6.5, has one number on every architecture.
const SYS_CACHESTAT: libc::c_long = 451;

#[repr(C)]
struct CacheRange {
    offset: u64,
    length: u64,
}

// struct cachestat: cached, dirty, writeback, evicted and recently evicted pages.
type CacheCounts = [u64; 5];

fn dirty_from_counts(result: io::Result<CacheCounts>) -> bool {
    result.is_ok_and(|counts| counts[1] > 0 || counts[2] > 0)
}

pub(super) fn should_stream_dirty(source: &File, length: u64) -> bool {
    if length == 0 || length > DIRTY_STREAM_MAX {
        return false;
    }
    #[cfg(test)]
    if let Some(result) = tests::cachestat_override(source, length) {
        return dirty_from_counts(result);
    }
    let range = CacheRange { offset: 0, length };
    let mut counts: CacheCounts = [0; 5];
    // SAFETY: `source` is an open file descriptor for the call, and both structs match Linux cachestat(2).
    let rc = unsafe {
        libc::syscall(
            SYS_CACHESTAT,
            source.as_raw_fd(),
            &raw const range,
            &raw mut counts,
            0,
        )
    };
    dirty_from_counts(if rc == 0 {
        Ok(counts)
    } else {
        Err(io::Error::last_os_error())
    })
}

pub(super) fn local(magic: Option<i64>) -> bool {
    magic.is_some_and(|m| {
        m != FUSE_MAGIC && !extclass::magic_is_network(m) && !durable::fat_magic_is_durable(m)
    })
}

// A server or a daemon such as rclone; a FUSE driver over a disk of its own, as ntfs-3g is, has a device major.
pub(super) fn server(magic: Option<i64>, dev: u64) -> bool {
    magic.is_some_and(|m| {
        extclass::magic_is_network(m) || (m == FUSE_MAGIC && libc::major(dev) == 0)
    })
}

fn clone_fatal(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EIO | libc::ENOMEM | libc::ENOSPC | libc::EDQUOT)
    )
}

fn clone_result(result: io::Result<()>) -> io::Result<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(error) if clone_fatal(&error) => Err(error),
        Err(_) => Ok(false),
    }
}

fn refused(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(
            libc::EXDEV
                | libc::EOPNOTSUPP
                | libc::EINVAL
                | libc::ENOTTY
                | libc::ENOSYS
                | libc::EISDIR
                | libc::ETXTBSY
                | libc::EPERM
                | libc::EACCES
                | libc::EBADF
                | libc::EAGAIN
        )
    )
}

pub(super) fn clone(source: &File, dest: &File) -> io::Result<bool> {
    #[cfg(test)]
    if let Some(clone) = tests::clone_override(source, dest) {
        return clone;
    }
    // SAFETY: `source` and `dest` are live open regular-file descriptors owned by `&File` for the
    // duration of this call, `libc::FICLONE` has the target's `libc::Ioctl` type, and the Linux
    // `FICLONE` ioctl takes the source `RawFd` by value with no pointer dereference.
    let result = unsafe { libc::ioctl(dest.as_raw_fd(), libc::FICLONE, source.as_raw_fd()) };
    clone_result(if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    })
}

pub(super) fn copy_slice(source: &File, dest: &File, remaining: u64) -> io::Result<Option<usize>> {
    let len = remaining.min(SLICE_BYTES as u64) as usize;
    #[cfg(test)]
    if let Some(result) = tests::range_override(source, dest, len) {
        return range_result(result);
    }
    // SAFETY: `source` and `dest` are live open regular-file descriptors owned by `&File` for the
    // duration of this call; null offset pointers are permitted by Linux `copy_file_range(2)` to
    // read and advance each file's current offset; `len` is bounded to `<= SLICE_BYTES` (8 MiB);
    // and `flags` is 0.
    let copied = unsafe {
        libc::copy_file_range(
            source.as_raw_fd(),
            std::ptr::null_mut(),
            dest.as_raw_fd(),
            std::ptr::null_mut(),
            len,
            0,
        )
    };
    range_result(if copied < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(copied as usize)
    })
}

fn range_result(result: io::Result<usize>) -> io::Result<Option<usize>> {
    match result {
        Ok(0) => Ok(None),
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if refused(&error) || error.kind() == io::ErrorKind::Interrupted => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "copykernel_tests.rs"]
mod tests;
