//! macOS APFS Copy-on-Write file cloning via `clonefile(2)` with atomic temp fallback.
use super::portable::unix_copy_fallback;
use crate::native::platform::Progress;
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

unsafe extern "C" {
    fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32) -> libc::c_int;
}

/// Attempts an instant APFS CoW `clonefile` into a sibling temp path and atomically renames over `dst`.
/// Falls back to standard copy on cross-volume (`EXDEV`) or non-APFS filesystems (`ENOTSUP`).
pub fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
    if let Some(progress) = progress
        && !progress(0)
    {
        return Err(io::ErrorKind::Interrupted.into());
    }
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dst.with_file_name(format!(".flea-clone-{}-{serial}", std::process::id()));
    if let (Ok(c_src), Ok(c_tmp)) = (
        CString::new(src.as_os_str().as_bytes()),
        CString::new(temp.as_os_str().as_bytes()),
    ) {
        if unsafe { clonefile(c_src.as_ptr(), c_tmp.as_ptr(), 0) } == 0 {
            match std::fs::rename(&temp, dst) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    let _ = std::fs::remove_file(&temp);
                    return Err(error);
                }
            }
        }
        let _ = std::fs::remove_file(&temp);
    }
    unix_copy_fallback(src, dst, progress)
}
