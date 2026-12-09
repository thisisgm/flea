use super::dot_hidden;
use crate::backend::listing::Listing;
use crate::error::{from_io, FleaError};
use crate::oflags::O_DIRECTORY;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

// d_type values from dirent.h: unknown 0, dir 4, link 10; only these decide the listing.
const DT_UNKNOWN: u8 = 0;
const DT_DIR: u8 = 4;
const DT_LNK: u8 = 10;
// fstatat flag asking for the link itself, so a symlink never resolves to its target here.
const AT_SYMLINK_NOFOLLOW: c_int = 0x100;
// st_mode file-type mask, the two types a typeless entry can resolve to, and the regular file a gvfs row's mode names.
pub(crate) const S_IFMT: u32 = 0o170000;
pub(crate) const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;
const S_IFLNK: u32 = 0o120000;
// st_mode offset inside struct stat: 24 on x86_64, 16 on aarch64; buffer oversized so neither arch overflows.
#[cfg(target_arch = "x86_64")]
const ST_MODE_OFF: usize = 24;
#[cfg(not(target_arch = "x86_64"))]
const ST_MODE_OFF: usize = 16;

// Sample dirent: d_type 4 with name "sub", d_type 0 with name "xfs-file"; unknown stays a dir.
fn dir_from_dtype(dtype: u8) -> (bool, bool) {
    match dtype {
        DT_DIR => (true, false),
        DT_LNK => (false, true),
        DT_UNKNOWN => (true, false),
        _ => (false, false),
    }
}

// Sample input: dtype 0 with mode 0o100644 answers (false, false); dtype 0 with None keeps (true, false).
fn dir_from_dtype_resolved(dtype: u8, mode: Option<u32>) -> (bool, bool) {
    if dtype != DT_UNKNOWN {
        return dir_from_dtype(dtype);
    }
    match mode {
        Some(m) if m & S_IFMT == S_IFDIR => (true, false),
        Some(m) if m & S_IFMT == S_IFLNK => (false, true),
        Some(_) => (false, false),
        None => (true, false),
    }
}

// Like readdir, a directory unlinked while held reaches EOF. Other read errors fail the scan.
fn finish_raw(code: c_int, path: &str) -> Result<(), FleaError> {
    if matches!(code, 0 | ENOENT) {
        return Ok(());
    }
    Err(from_io("scan", path, &io::Error::from_raw_os_error(code)))
}

const DENTS_BYTES: usize = 128 * 1024;
// Byte offsets in linux_dirent64, as used by searchread.
const RECLEN_AT: usize = 16;
const TYPE_AT: usize = 18;
const NAME_AT: usize = 19;
const ENOENT: c_int = 2;
const O_CLOEXEC: c_int = 0o2000000;

extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn getdents64(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn fstat(fd: c_int, buf: *mut c_void) -> c_int;
    fn fstatat(fd: c_int, path: *const c_char, buf: *mut c_void, flags: c_int) -> c_int;
}

fn open_dir(path: &Path) -> io::Result<File> {
    let path =
        CString::new(path.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let fd = unsafe { open(path.as_ptr(), O_DIRECTORY | O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn base_dev(fd: RawFd) -> u64 {
    // struct stat starts with st_dev on x86_64 and aarch64.
    let mut buf = [0u64; 64];
    if unsafe { fstat(fd, buf.as_mut_ptr().cast()) } == 0 {
        buf[0]
    } else {
        0
    }
}

fn stat_mode_at(fd: RawFd, name: &CStr) -> Option<u32> {
    let mut buf = [0u64; 64];
    if unsafe {
        fstatat(
            fd,
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return None;
    }
    let mode = unsafe {
        buf.as_ptr()
            .cast::<u8>()
            .add(ST_MODE_OFF)
            .cast::<u32>()
            .read_unaligned()
    };
    Some(mode)
}

fn dirent(buf: &[u8]) -> Option<(usize, u8, &CStr)> {
    let len = u16::from_ne_bytes(buf.get(RECLEN_AT..TYPE_AT)?.try_into().ok()?) as usize;
    let name = CStr::from_bytes_until_nul(buf.get(NAME_AT..len)?).ok()?;
    Some((len, buf[TYPE_AT], name))
}

pub(super) fn scan_raw(path: &str, hidden: bool, l: &mut Listing) -> Result<(), FleaError> {
    let dir =
        open_dir(&flea::bytename::text_path(path)).map_err(|err| from_io("scan", path, &err))?;
    let fd = dir.as_raw_fd();
    l.base_dev = base_dev(fd);

    let mut has_dot_hidden = false;
    let mut buf = [0u8; DENTS_BYTES];
    loop {
        let read = unsafe { getdents64(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if read <= 0 {
            if read < 0 {
                let err = io::Error::last_os_error();
                finish_raw(err.raw_os_error().unwrap_or_default(), path)?;
            }
            break;
        }
        let mut entries = &buf[..read as usize];
        while !entries.is_empty() {
            let (len, dtype, name) = dirent(entries).ok_or_else(|| {
                from_io("scan", path, &io::Error::from(io::ErrorKind::InvalidData))
            })?;
            entries = &entries[len..];
            let bytes = name.to_bytes();
            if matches!(bytes, b"." | b"..") {
                continue;
            }
            if !hidden && bytes.starts_with(b".") {
                has_dot_hidden |= bytes == dot_hidden::NAME.as_bytes();
                continue;
            }
            let (is_dir, is_link) = if dtype == DT_UNKNOWN {
                dir_from_dtype_resolved(dtype, stat_mode_at(fd, name))
            } else {
                dir_from_dtype(dtype)
            };
            l.push_entry(&flea::bytename::name_text(bytes), is_dir, is_link);
        }
    }
    if has_dot_hidden {
        if let Some(hidden_names) = dot_hidden::read_at(fd) {
            l.spans.retain(|span| {
                let name = &l.names[span.off as usize..span.off as usize + span.len as usize];
                !hidden_names.contains(flea::bytename::text_name(name).as_bytes())
            });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
