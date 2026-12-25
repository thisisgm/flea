use super::dot_hidden;
use crate::backend::listing::Listing;
use crate::error::{from_io, FleaError};
use crate::oflags::O_DIRECTORY;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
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
// Sample input: code 5 answers Err, code 0 or ENOENT answers Ok; scan_raw returns exactly this.
fn finish_raw(code: c_int, path: &str) -> Result<(), FleaError> {
    if matches!(code, 0 | ENOENT) {
        return Ok(());
    }
    Err(from_io("scan", path, &io::Error::from_raw_os_error(code)))
}

const DENTS_BYTES: usize = 128 * 1024;
// 512 bytes aligned to u64, oversized for struct stat on both x86_64 and aarch64.
const STAT_BUF_WORDS: usize = 64;
// Byte offsets in linux_dirent64 (ino, off, reclen, type, then NUL-terminated name), as used by searchread.
const RECLEN_AT: usize = 16;
const TYPE_AT: usize = 18;
const NAME_AT: usize = 19;
const ENOENT: c_int = 2;
const O_CLOEXEC: c_int = 0o2000000;

unsafe extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn getdents64(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn fstatat(fd: c_int, path: *const c_char, buf: *mut c_void, flags: c_int) -> c_int;
}

fn open_dir(path: &Path) -> io::Result<File> {
    let path =
        CString::new(path.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: path is a NUL-terminated string alive for the call, and the negative return is checked below.
    let fd = unsafe { open(path.as_ptr(), O_DIRECTORY | O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: open returned this descriptor and nothing else holds it.
    Ok(unsafe { File::from_raw_fd(fd) })
}

// Sample input: raw bytes "f.txt" under an open dir fd answer Some(0o100644); vanished answers None.
fn stat_mode_at(fd: RawFd, name: &CStr) -> Option<u32> {
    let mut buf = [0u64; STAT_BUF_WORDS];
    // SAFETY: name is NUL-terminated and buf is the size of struct stat, which is all fstatat writes.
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
    // SAFETY: st_mode lies inside buf at this offset, and the read is unaligned.
    let mode = unsafe {
        buf.as_ptr()
            .cast::<u8>()
            .add(ST_MODE_OFF)
            .cast::<u32>()
            .read_unaligned()
    };
    Some(mode)
}

// Sample input: a 32-byte linux_dirent64 record with reclen 32, d_type 4, and "sub\0" answers Some((32, 4, c"sub")); a truncated slice answers None.
pub(in crate::backend) fn dirent(buf: &[u8]) -> Option<(usize, u8, &CStr)> {
    let len = u16::from_ne_bytes(buf.get(RECLEN_AT..TYPE_AT)?.try_into().ok()?) as usize;
    let name = CStr::from_bytes_until_nul(buf.get(NAME_AT..len)?).ok()?;
    Some((len, buf[TYPE_AT], name))
}

// Raw getdents with an fstatat fallback for typeless entries only, so xfs ftype=0 resolves before any order.
pub(super) fn scan_raw(path: &str, hidden: bool, l: &mut Listing) -> Result<usize, FleaError> {
    // The folder's exact bytes, so a folder whose own name is not UTF-8 lists like any other.
    let dir =
        open_dir(&flea::bytename::text_path(path)).map_err(|err| from_io("scan", path, &err))?;
    let fd = dir.as_raw_fd();
    // The held folder's device reaches window metadata even when the initial pass never needed its threading gate.
    if let Ok(meta) = dir.metadata() {
        l.base_dev = meta.dev();
        l.base_ino = Some(meta.ino());
    }

    let mut has_dot_hidden = false;
    let mut scanned = 0usize;
    // Zeroed once: the kernel skips the padding after a name, so only an initialized buffer may be read as bytes.
    let mut buf = [0u8; DENTS_BYTES];
    loop {
        // SAFETY: dir keeps fd open for the call, and the kernel writes at most buf.len() bytes into buf.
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
            scanned += 1;
            if bytes.starts_with(b".") {
                has_dot_hidden |= bytes == dot_hidden::NAME.as_bytes();
                if !hidden {
                    continue;
                }
            }
            // corner: typeless entries resolve by fstatat on the open dir fd, so the order is built on true types.
            let (is_dir, is_link) = if dtype == DT_UNKNOWN {
                dir_from_dtype_resolved(dtype, stat_mode_at(fd, name))
            } else {
                dir_from_dtype(dtype)
            };
            l.push_entry(&flea::bytename::name_text(bytes), is_dir, is_link);
        }
    }
    if has_dot_hidden && let Some(hidden_names) = dot_hidden::read_at(fd) {
        l.spans.retain_mut(|span| {
            let name = &l.names[span.off as usize..span.off as usize + span.len as usize];
            if hidden_names.contains(flea::bytename::text_name(name).as_bytes()) {
                span.mark_hidden();
                hidden
            } else {
                true
            }
        });
    }
    Ok(scanned)
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
