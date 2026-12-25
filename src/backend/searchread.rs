// Name/type enumeration with explicit read failures and a stat fallback only for DT_UNKNOWN.
use super::scan::dot_hidden;
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::collections::HashSet;
use std::ffi::{c_char, c_int, CStr, CString, OsStr};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub(crate) fn is_hidden(name: &OsStr) -> bool {
    name.as_bytes().first() == Some(&b'.')
}

#[path = "searchread_bound.rs"]
mod bound;
#[path = "searchread_gvfs.rs"]
pub(in crate::backend) mod gvfs;
pub(super) use bound::bounded;
#[cfg(test)]
pub(super) use bound::{bounded_observed, bounded_with, gvfs_budget, set_test_gvfs_budget};
pub(super) use bound::bounded_opened;

#[derive(Clone, Copy)]
pub(crate) struct RowFlags(pub(super) u8);

impl RowFlags {
    const DIR: u8 = 1;
    const RULE_HIDDEN: u8 = 2;
    const SYMLINK: u8 = 4;
    pub(super) const MASK: u8 = Self::DIR | Self::RULE_HIDDEN | Self::SYMLINK;

    pub(crate) fn new(is_dir: bool, rule_hidden: bool) -> Self {
        Self(u8::from(is_dir) | (u8::from(rule_hidden) * Self::RULE_HIDDEN))
    }

    pub(crate) fn is_dir(self) -> bool {
        self.0 & Self::DIR != 0
    }

    pub(super) fn is_symlink(self) -> bool {
        self.0 & Self::SYMLINK != 0
    }

    pub(crate) fn rule_hidden(self) -> bool {
        self.0 & Self::RULE_HIDDEN != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct GioStat {
    pub mode: u32,
    pub size: u64,
    pub mtime: i64,
}

#[derive(Default)]
pub(crate) struct Directory {
    names: Vec<u8>,
    spans: Vec<Span>,
    gio_stats: Vec<GioStat>,
    gio_targets: Vec<(u32, String)>,
    pub partial: Option<&'static str>,
    pub skipped: bool,
    pub watch_failed: bool,
    dot_hidden: Option<HashSet<Vec<u8>>>,
    #[cfg(test)]
    pub stats: usize,
}

struct Span {
    start: u32,
    len: u16,
    kind: EntryKind,
}

const MAX_RETAINED_NAME_BYTES: usize = 64 * 1024;
const MAX_RETAINED_SPANS: usize = 4096;

impl Directory {
    pub(super) fn reset(&mut self, watch_failed: bool) {
        self.names.clear();
        if self.names.capacity() > MAX_RETAINED_NAME_BYTES {
            self.names = Vec::new();
        }
        self.spans.clear();
        if self.spans.capacity() > MAX_RETAINED_SPANS {
            self.spans = Vec::new();
        }
        self.gio_stats.clear();
        if self.gio_stats.capacity() > MAX_RETAINED_SPANS {
            self.gio_stats = Vec::new();
        }
        self.gio_targets.clear();
        self.partial = None;
        self.skipped = false;
        self.watch_failed = watch_failed;
        self.dot_hidden = None;
        #[cfg(test)]
        {
            self.stats = 0;
        }
    }

    pub(super) fn len(&self) -> usize {
        self.spans.len()
    }

    #[cfg(test)]
    pub(super) fn entries(&self) -> impl Iterator<Item = (&OsStr, bool)> {
        self.typed_entries()
            .map(|(name, kind)| (name, kind == EntryKind::Directory))
    }

    fn typed_entries(&self) -> impl Iterator<Item = (&OsStr, EntryKind)> {
        self.spans.iter().map(|span| {
            let start = span.start as usize;
            let bytes = &self.names[start..start + usize::from(span.len)];
            (OsStr::from_bytes(bytes), span.kind)
        })
    }

    pub(super) fn visible_entries(
        &self,
        show_hidden: bool,
    ) -> impl Iterator<Item = (&OsStr, RowFlags)> {
        self.typed_entries().filter_map(move |(name, kind)| {
            let rule_hidden = self
                .dot_hidden
                .as_ref()
                .is_some_and(|names| names.contains(name.as_bytes()));
            let mut flags = RowFlags::new(kind == EntryKind::Directory, rule_hidden);
            if kind == EntryKind::Symlink {
                flags.0 |= RowFlags::SYMLINK;
            }
            (show_hidden || (!rule_hidden && !is_hidden(name))).then_some((name, flags))
        })
    }

    fn push(&mut self, bytes: &[u8], kind: EntryKind) -> Result<(), &'static str> {
        let start = u32::try_from(self.names.len()).map_err(|_| "capacity")?;
        let len = u16::try_from(bytes.len()).map_err(|_| "capacity")?;
        self.names
            .try_reserve(bytes.len())
            .map_err(|_| "allocation")?;
        self.spans.try_reserve(1).map_err(|_| "allocation")?;
        self.names.extend_from_slice(bytes);
        self.spans.push(Span { start, len, kind });
        Ok(())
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

const DENTS_BYTES: usize = 131072;
// A linux_dirent64 record: d_ino 1234 at 0, d_off at 8, d_reclen 32 at 16, d_type 8 (DT_REG) at 18, "a.txt\0" at 19, padded to 8 bytes.
const RECLEN_AT: usize = 16;
const TYPE_AT: usize = 18;
const NAME_AT: usize = 19;
const ENOENT: i32 = 2;
const AT_SYMLINK_NOFOLLOW: c_int = 0x100;
const AT_NO_AUTOMOUNT: c_int = 0x800;

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn getdents64(fd: c_int, buf: *mut std::ffi::c_void, count: usize) -> isize;
    fn fstatat(fd: c_int, path: *const c_char, buf: *mut std::ffi::c_void, flags: c_int) -> c_int;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryKind {
    Directory,
    Symlink,
    Other,
}

fn entry_kind(
    dtype: u8,
    mut stat: impl FnMut(c_int) -> std::io::Result<u32>,
) -> std::io::Result<EntryKind> {
    let dtype = if dtype == 0 {
        (stat(AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT)? >> 12) as u8
    } else {
        dtype
    };
    Ok(match dtype {
        4 => EntryKind::Directory,
        10 => EntryKind::Symlink,
        _ => EntryKind::Other,
    })
}

#[cfg(test)]
fn directory_type(
    dtype: u8,
    mut fallback: impl FnMut() -> std::io::Result<u32>,
) -> std::io::Result<bool> {
    entry_kind(dtype, |_| fallback()).map(|kind| kind == EntryKind::Directory)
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
    progress: impl FnMut(usize),
    options: ReadOptions,
    stop: impl Fn() -> bool,
    opened: impl FnOnce(&File) -> std::io::Result<OpenDirectory>,
) -> std::io::Result<Directory> {
    let handle = open_path(dir, options.follow)?;
    let OpenDirectory::Read { watch_failed } = opened(&handle)? else {
        return Ok(Directory {
            skipped: true,
            ..Directory::default()
        });
    };
    let mut out = Directory::default();
    read_file_into(&handle, unknown, progress, stop, watch_failed, &mut out);
    Ok(out)
}

pub(super) fn open_path(dir: &Path, follow: bool) -> std::io::Result<File> {
    let path = CString::new(dir.as_os_str().as_bytes())?;
    let flags = 0x80000 | O_DIRECTORY | if follow { 0 } else { O_NOFOLLOW };
    let raw = unsafe { open(path.as_ptr(), flags) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(raw) })
}

pub(super) fn read_file_into(
    handle: &File,
    unknown: bool,
    mut progress: impl FnMut(usize),
    stop: impl Fn() -> bool,
    watch_failed: bool,
    out: &mut Directory,
) {
    let fd = handle.as_raw_fd();
    out.reset(watch_failed);
    let mut has_dot_hidden = false;
    let mut buf = std::mem::MaybeUninit::<[u64; DENTS_BYTES / 8]>::uninit();
    loop {
        if stop() {
            out.partial = Some("cancelled");
            return;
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
            return;
        }
        let base = buf.as_ptr().cast::<u8>();
        let mut at = 0;
        while at < read as usize {
            let entry = unsafe { base.add(at) };
            let reclen =
                unsafe { std::ptr::read_unaligned(entry.add(RECLEN_AT).cast::<u16>()) } as usize;
            if reclen == 0 {
                out.partial.get_or_insert("unreadable");
                return;
            }
            at += reclen;
            // Inode 0 is a live file too: gvfsd-fuse sends it for every name past the first part of a large folder.
            if stop() {
                out.partial = Some("cancelled");
                return;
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
            let kind = entry_kind(dtype, |flags| {
                #[cfg(test)]
                {
                    out.stats += 1;
                }
                let mut buf = [0u64; 64];
                // SAFETY: fd is a live directory fd, name is a NUL-terminated CStr from getdents64,
                // and buf is an aligned 512-byte stack buffer.
                if unsafe { fstatat(fd, name.as_ptr(), buf.as_mut_ptr().cast(), flags) } != 0 {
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
                Ok(kind) => {
                    if let Err(reason) = out.push(bytes, kind) {
                        out.partial = Some(reason);
                        return;
                    }
                    progress(out.len());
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
