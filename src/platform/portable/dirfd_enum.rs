//! Fast POSIX directory enumeration relative to one open `dirfd` (`opendir`/`readdir`/`fstatat`).
//! Avoids allocating a `PathBuf` or re-traversing parent components for every entry on Linux and macOS.
use crate::native::platform::{DirEntry, EntryKind};
use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

struct DirGuard(*mut libc::DIR);

impl Drop for DirGuard {
    fn drop(&mut self) {
        unsafe { libc::closedir(self.0) };
    }
}

pub(crate) fn read_dir(dir: &Path, mut visit: impl FnMut(DirEntry<'_>) -> bool) -> io::Result<()> {
    let c_dir = CString::new(dir.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let raw = unsafe { libc::opendir(c_dir.as_ptr()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let guard = DirGuard(raw);
    let fd = unsafe { libc::dirfd(guard.0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    loop {
        let ent = unsafe { libc::readdir(guard.0) };
        if ent.is_null() {
            break;
        }
        let name_c = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        let bytes = name_c.to_bytes();
        if matches!(bytes, b"." | b"..") {
            continue;
        }
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstatat(fd, name_c.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
            continue;
        }
        let mode_type = st.st_mode & libc::S_IFMT;
        let kind = if mode_type == libc::S_IFDIR {
            EntryKind::Dir
        } else if mode_type == libc::S_IFLNK {
            let mut target: libc::stat = unsafe { std::mem::zeroed() };
            if unsafe { libc::fstatat(fd, name_c.as_ptr(), &mut target, 0) } == 0
                && (target.st_mode & libc::S_IFMT) == libc::S_IFDIR
            {
                EntryKind::DirLink
            } else {
                EntryKind::FileLink
            }
        } else {
            EntryKind::File
        };
        let hidden = bytes.starts_with(b".");
        let entry = DirEntry {
            name: OsStr::from_bytes(bytes),
            utf8: std::str::from_utf8(bytes).ok(),
            kind,
            hidden,
            size: st.st_size.max(0) as u64,
            mtime: st.st_mtime as i64,
        };
        if !visit(entry) {
            break;
        }
    }
    Ok(())
}
