//! Linux kernel-accelerated file copy: `FICLONE` (instant btrfs/xfs reflink) -> `copy_file_range`
//! (zero-copy in-kernel copy with mid-file progress & cancel) -> buffered fallback, renamed atomically.
use crate::native::platform::Progress;
use std::fs::{File, FileTimes, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// `FICLONE` ioctl (`_IOW(0x94, 9, int)`), identical on x86_64 and aarch64 Linux.
const FICLONE: libc::c_ulong = 0x4004_9409;
/// Copy chunk size when reporting mid-file progress or checking cancellation.
const CHUNK_BYTES: usize = 4 * 1024 * 1024;

pub fn copy_file(src: &Path, dst: &Path, progress: Option<Progress<'_>>) -> io::Result<()> {
    if let Some(progress) = progress
        && !progress(0)
    {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut reader = File::open(src)?;
    let meta = reader.metadata()?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let temp = dst.with_file_name(format!(".flea-copy-{}-{serial}", std::process::id()));
    let result = (|| -> io::Result<()> {
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        // 1. Instant CoW reflink on btrfs/xfs/bcachefs.
        let cloned = unsafe { libc::ioctl(writer.as_raw_fd(), FICLONE as _, reader.as_raw_fd()) };
        if cloned != 0 {
            copy_data(&mut reader, &mut writer, meta.len(), progress)?;
        }
        let _ = writer.set_permissions(meta.permissions());
        if let Ok(mtime) = meta.modified() {
            let _ = writer.set_times(FileTimes::new().set_modified(mtime));
        }
        drop(writer);
        std::fs::rename(&temp, dst)
    })();
    result.inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

fn copy_data(
    reader: &mut File,
    writer: &mut File,
    total: u64,
    progress: Option<Progress<'_>>,
) -> io::Result<()> {
    let mut copied = 0u64;
    while copied < total {
        let ask = (total - copied).min(CHUNK_BYTES as u64) as usize;
        let n = unsafe {
            libc::copy_file_range(
                reader.as_raw_fd(),
                std::ptr::null_mut(),
                writer.as_raw_fd(),
                std::ptr::null_mut(),
                ask,
                0,
            )
        };
        if n > 0 {
            copied += n as u64;
            if let Some(progress) = progress
                && !progress(copied)
            {
                return Err(io::ErrorKind::Interrupted.into());
            }
            continue;
        }
        if n == 0 {
            break;
        }
        let err = io::Error::last_os_error();
        match err.raw_os_error() {
            Some(libc::EINTR) => continue,
            Some(libc::EXDEV | libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP) => {
                io::copy(reader, writer)?;
                break;
            }
            _ => return Err(err),
        }
    }
    Ok(())
}
