//! Single-file copy and delete. `CopyFileExW` carries times, attributes and alternate streams, among them
//! the mark that a file came from the internet, and clones blocks where the volume can.
use super::{enumerate, with_long};
use crate::native::platform::{EntryKind, Progress};
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    CopyFileExW, DeleteFileW, GetFileAttributesW, RemoveDirectoryW, SetFileAttributesW,
    FILE_ATTRIBUTE_READONLY, INVALID_FILE_ATTRIBUTES,
};

const PROGRESS_CONTINUE: u32 = 0;
const PROGRESS_CANCEL: u32 = 1;
const COPY_FILE_COPY_SYMLINK: u32 = 0x800;

pub fn kind(path: &Path) -> io::Result<EntryKind> {
    enumerate::kind_of(path)
}

unsafe extern "system" fn report(
    _size: i64,
    copied: i64,
    _stream_size: i64,
    _stream_copied: i64,
    _stream: u32,
    _reason: u32,
    _src: HANDLE,
    _dst: HANDLE,
    data: *const core::ffi::c_void,
) -> u32 {
    // `data` is the borrowed closure `copy` passed, alive until CopyFileExW returns. A panic must not cross into it.
    let progress = unsafe { &*data.cast::<Progress<'_>>() };
    let go_on = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        progress(copied.max(0) as u64)
    }));
    if go_on.unwrap_or(false) {
        PROGRESS_CONTINUE
    } else {
        PROGRESS_CANCEL
    }
}

pub fn copy(src: &Path, dst: &Path, flags: u32, progress: Option<Progress<'_>>) -> io::Result<()> {
    with_long(src, |src| {
        with_long(dst, |dst| {
            let once = || {
                let (routine, data): (
                    Option<unsafe extern "system" fn(_, _, _, _, _, _, _, _, _) -> _>,
                    _,
                ) = match &progress {
                    Some(progress) => (Some(report), std::ptr::from_ref(progress).cast()),
                    None => (None, std::ptr::null()),
                };
                match unsafe {
                    CopyFileExW(
                        src.as_ptr(),
                        dst.as_ptr(),
                        routine,
                        data,
                        std::ptr::null_mut(),
                        flags,
                    )
                } {
                    0 => Err(io::Error::last_os_error()),
                    _ => Ok(()),
                }
            };
            // Replacing a read-only file is refused until it is writable.
            once().or_else(|error| {
                if denied(&error) && clear_read_only(dst) {
                    once()
                } else {
                    Err(error)
                }
            })
        })
    })
}

pub fn copy_link(src: &Path, dst: &Path, to_dir: bool) -> io::Result<()> {
    if to_dir {
        // A junction comes back as a symlink to the same place, which needs Developer Mode or elevation.
        return std::os::windows::fs::symlink_dir(std::fs::read_link(src)?, dst);
    }
    copy(src, dst, COPY_FILE_COPY_SYMLINK, None)
}

fn denied(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)
}

/// Whether the read-only bit was set, and now is not.
fn clear_read_only(path: &[u16]) -> bool {
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    attributes != INVALID_FILE_ATTRIBUTES
        && attributes & FILE_ATTRIBUTE_READONLY != 0
        && unsafe { SetFileAttributesW(path.as_ptr(), attributes & !FILE_ATTRIBUTE_READONLY) } != 0
}

pub fn remove(path: &Path, dir: bool) -> io::Result<()> {
    with_long(path, |path| {
        let once = || {
            let removed = unsafe {
                if dir {
                    RemoveDirectoryW(path.as_ptr())
                } else {
                    DeleteFileW(path.as_ptr())
                }
            };
            if removed == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        };
        once().or_else(|error| {
            if denied(&error) && clear_read_only(path) {
                once()
            } else {
                Err(error)
            }
        })
    })
}
