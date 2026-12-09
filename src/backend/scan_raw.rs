use super::dot_hidden;
use crate::backend::listing::Listing;
use crate::error::{from_io, FleaError};
use std::ffi::{c_char, c_int, CString};
use std::fs;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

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

// Sample input: code 5 answers Err, code 0 answers Ok; scan_raw returns exactly this.
fn finish_raw(code: c_int, path: &str) -> Result<(), FleaError> {
    if code != 0 {
        return Err(from_io(
            "scan",
            path,
            &std::io::Error::from_raw_os_error(code),
        ));
    }
    Ok(())
}

// dirent as the kernel lays it: ino, off, reclen, type, then the NUL-terminated name.
#[repr(C)]
struct Dirent {
    ino: u64,
    off: i64,
    reclen: u16,
    dtype: u8,
    name: [c_char; 256],
}

extern "C" {
    fn opendir(path: *const c_char) -> *mut std::ffi::c_void;
    fn readdir(dir: *mut std::ffi::c_void) -> *mut Dirent;
    fn closedir(dir: *mut std::ffi::c_void) -> c_int;
    fn dirfd(dir: *mut std::ffi::c_void) -> c_int;
    fn fstatat(
        dirfd: c_int,
        path: *const c_char,
        buf: *mut std::ffi::c_void,
        flags: c_int,
    ) -> c_int;
    fn __errno_location() -> *mut c_int;
}

// Sample input: raw bytes "f.txt" under an open dir fd answer Some(0o100644); vanished answers None.
fn stat_mode_at(fd: c_int, raw: &[u8]) -> Option<u32> {
    if fd < 0 {
        return None;
    }
    let name = CString::new(raw).ok()?;
    let mut buf = [0u8; 512];
    if unsafe {
        fstatat(
            fd,
            name.as_ptr(),
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return None;
    }
    Some(u32::from_ne_bytes([
        buf[ST_MODE_OFF],
        buf[ST_MODE_OFF + 1],
        buf[ST_MODE_OFF + 2],
        buf[ST_MODE_OFF + 3],
    ]))
}

// Raw getdents with an fstatat fallback for typeless entries only, so xfs ftype=0 resolves before any order.
pub(super) fn scan_raw(path: &str, hidden: bool, l: &mut Listing) -> Result<(), FleaError> {
    // The folder's exact bytes, so a folder whose own name is not UTF-8 lists like any other.
    let c = match CString::new(std::os::unix::ffi::OsStrExt::as_bytes(
        flea::bytename::text_path(path).as_os_str(),
    )) {
        Ok(c) => c,
        Err(_) => {
            return Err(from_io(
                "scan",
                path,
                &std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid input"),
            ))
        }
    };
    let dir = unsafe { opendir(c.as_ptr()) };
    if dir.is_null() {
        return Err(from_io("scan", path, &std::io::Error::last_os_error()));
    }
    let fd = unsafe { dirfd(dir) };
    // The held folder's device reaches window metadata even when the initial pass never needed its threading gate.
    l.base_dev = fs::metadata(format!("/proc/self/fd/{fd}"))
        .map(|meta| meta.dev())
        .unwrap_or(0);
    let mut has_dot_hidden = false;
    let code = loop {
        unsafe { *__errno_location() = 0 };
        let entry = unsafe { readdir(dir) };
        if entry.is_null() {
            break unsafe { *__errno_location() };
        }
        let dtype = unsafe { (*entry).dtype };
        let bytes: Vec<u8> = unsafe {
            (*entry)
                .name
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| b as u8)
                .collect()
        };
        // A name that is not UTF-8 keeps its exact bytes in its text, so a row never names its lossy twin.
        let name = flea::bytename::name_text(&bytes);
        // readdir returns . and .. like any other entry, while ReadDir filters them.
        if name == "." || name == ".." {
            continue;
        }
        if name.starts_with('.') {
            has_dot_hidden |= name == dot_hidden::NAME;
            if !hidden {
                continue;
            }
        }
        // corner: typeless entries resolve by fstatat on the open dir fd, so the order is built on true types.
        let (is_dir, is_link) = if dtype == DT_UNKNOWN {
            dir_from_dtype_resolved(dtype, stat_mode_at(fd, &bytes))
        } else {
            dir_from_dtype(dtype)
        };
        l.push_entry(&name, is_dir, is_link);
    };
    if code == 0 && has_dot_hidden {
        if let Some(hidden_names) = dot_hidden::read_at(fd) {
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
    }
    unsafe { closedir(dir) };
    finish_raw(code, path)
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
