// Name/type enumeration with explicit read failures and a stat fallback only for DT_UNKNOWN.
use super::{scan::dot_hidden, searchindex::is_hidden};
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::collections::HashSet;
use std::ffi::{c_char, c_int, CStr, CString, OsString};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

#[path = "searchread_bound.rs"]
mod bound;
pub(super) use bound::bounded;
#[cfg(test)]
pub(super) use bound::bounded_observed;
pub(super) use bound::bounded_opened;

#[derive(Clone, Copy)]
pub(crate) struct RowFlags(pub(super) u8);

impl RowFlags {
    const DIR: u8 = 1;
    const RULE_HIDDEN: u8 = 2;
    pub(super) const MASK: u8 = Self::DIR | Self::RULE_HIDDEN;

    pub(crate) fn new(is_dir: bool, rule_hidden: bool) -> Self {
        Self(u8::from(is_dir) | (u8::from(rule_hidden) * Self::RULE_HIDDEN))
    }

    pub(crate) fn is_dir(self) -> bool {
        self.0 & Self::DIR != 0
    }

    pub(crate) fn rule_hidden(self) -> bool {
        self.0 & Self::RULE_HIDDEN != 0
    }
}

#[derive(Default)]
pub(crate) struct Directory {
    pub entries: Vec<(OsString, bool)>,
    pub partial: Option<&'static str>,
    pub skipped: bool,
    pub watch_failed: bool,
    dot_hidden: Option<HashSet<Vec<u8>>>,
    #[cfg(test)]
    pub stats: usize,
}

impl Directory {
    pub(super) fn into_visible_entries(
        self,
        show_hidden: bool,
    ) -> impl Iterator<Item = (OsString, RowFlags)> {
        let rules = self.dot_hidden;
        self.entries.into_iter().filter_map(move |(name, is_dir)| {
            let rule_hidden = rules
                .as_ref()
                .is_some_and(|names| names.contains(name.as_bytes()));
            (show_hidden || (!rule_hidden && !is_hidden(&name)))
                .then_some((name, RowFlags::new(is_dir, rule_hidden)))
        })
    }
}

pub(super) enum OpenDirectory {
    Read { watch_failed: bool },
    Skip,
}

#[derive(Clone, Copy, Default)]
pub(super) struct ReadOptions {
    pub follow: bool,
}

const DENTS_BYTES: usize = 32768;
// A linux_dirent64 record: d_ino 1234 at 0, d_off at 8, d_reclen 32 at 16, d_type 8 (DT_REG) at 18, "a.txt\0" at 19, padded to 8 bytes.
const RECLEN_AT: usize = 16;
const TYPE_AT: usize = 18;
const NAME_AT: usize = 19;
const ENOENT: i32 = 2;
const AT_SYMLINK_NOFOLLOW: c_int = 0x100;
const AT_NO_AUTOMOUNT: c_int = 0x800;

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn getdents64(fd: c_int, buf: *mut std::ffi::c_void, count: usize) -> isize;
    fn fstatat(fd: c_int, path: *const c_char, buf: *mut std::ffi::c_void, flags: c_int) -> c_int;
}

fn directory_type(
    dtype: u8,
    fallback: impl FnOnce() -> std::io::Result<u32>,
) -> std::io::Result<bool> {
    if dtype != 0 {
        return Ok(dtype == 4);
    }
    fallback().map(|mode| mode & 0o170000 == 0o040000)
}

pub(super) fn read_interruptible(
    dir: &Path,
    options: ReadOptions,
    stop: impl Fn() -> bool,
    progress: impl FnMut(usize),
    opened: impl FnOnce(&File) -> std::io::Result<OpenDirectory>,
) -> std::io::Result<Directory> {
    if stop() {
        return Ok(Directory {
            partial: Some("cancelled"),
            ..Directory::default()
        });
    }
    read_observing(dir, false, progress, options, stop, opened)
}

// Raw getdents64 into a stack buffer: fdopendir would add an fstat, two fcntl calls and a 32 KiB heap buffer per directory.
fn read_observing(
    dir: &Path,
    unknown: bool,
    mut progress: impl FnMut(usize),
    options: ReadOptions,
    stop: impl Fn() -> bool,
    opened: impl FnOnce(&File) -> std::io::Result<OpenDirectory>,
) -> std::io::Result<Directory> {
    let path = CString::new(dir.as_os_str().as_bytes())?;
    let flags = 0x80000 | O_DIRECTORY | if options.follow { 0 } else { O_NOFOLLOW };
    let raw = unsafe { open(path.as_ptr(), flags) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let handle = unsafe { File::from_raw_fd(raw) };
    let fd = handle.as_raw_fd();
    let mut out = Directory::default();
    let OpenDirectory::Read { watch_failed } = opened(&handle)? else {
        out.skipped = true;
        return Ok(out);
    };
    out.watch_failed = watch_failed;
    let mut has_dot_hidden = false;
    let mut buf = std::mem::MaybeUninit::<[u64; DENTS_BYTES / 8]>::uninit();
    loop {
        if stop() {
            out.partial = Some("cancelled");
            return Ok(out);
        }
        let read = unsafe { getdents64(fd, buf.as_mut_ptr().cast(), DENTS_BYTES) };
        if read <= 0 {
            // As glibc's readdir does, ENOENT from a directory removed while open reads as its end.
            if read < 0 && std::io::Error::last_os_error().raw_os_error() != Some(ENOENT) {
                out.partial.get_or_insert("unreadable");
            }
            if has_dot_hidden && !stop() {
                out.dot_hidden = dot_hidden::read_at(fd);
            }
            return Ok(out);
        }
        let base = buf.as_ptr().cast::<u8>();
        let mut at = 0;
        while at < read as usize {
            let entry = unsafe { base.add(at) };
            let reclen =
                unsafe { std::ptr::read_unaligned(entry.add(RECLEN_AT).cast::<u16>()) } as usize;
            if reclen == 0 {
                out.partial.get_or_insert("unreadable");
                return Ok(out);
            }
            at += reclen;
            // glibc's readdir skips a record whose inode is 0, a deleted entry.
            if unsafe { std::ptr::read_unaligned(entry.cast::<u64>()) } == 0 {
                continue;
            }
            if stop() {
                out.partial = Some("cancelled");
                return Ok(out);
            }
            let name = unsafe { CStr::from_ptr(entry.add(NAME_AT).cast::<c_char>()) };
            let bytes = name.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            has_dot_hidden |= bytes == dot_hidden::NAME.as_bytes();
            let dtype = if unknown {
                0
            } else {
                unsafe { *entry.add(TYPE_AT) }
            };
            let kind = directory_type(dtype, || {
                #[cfg(test)]
                {
                    out.stats += 1;
                }
                let mut buf = [0u64; 64];
                if unsafe {
                    fstatat(
                        fd,
                        name.as_ptr(),
                        buf.as_mut_ptr().cast(),
                        AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT,
                    )
                } != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_arch = "x86_64")]
                let off = 24;
                #[cfg(not(target_arch = "x86_64"))]
                let off = 16;
                let mode = unsafe {
                    std::ptr::read_unaligned(buf.as_ptr().cast::<u8>().add(off).cast::<u32>())
                };
                Ok(mode)
            });
            match kind {
                Ok(is_dir) => {
                    let mut raw = Vec::new();
                    if raw.try_reserve_exact(bytes.len()).is_err()
                        || out.entries.try_reserve(1).is_err()
                    {
                        out.partial = Some("allocation");
                        return Ok(out);
                    }
                    raw.extend_from_slice(bytes);
                    out.entries.push((OsString::from_vec(raw), is_dir));
                    progress(out.entries.len());
                }
                Err(_) => {
                    out.partial.get_or_insert("unreadable");
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "searchread_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::{read, read_root};
