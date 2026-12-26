//! Non-recursive 1st-level child item counts for visible directory rows (#533).
#[path = "dircount_stamp.rs"]
mod stamp;
pub use stamp::*;

use crate::backend::dirsize::{probe_row_access, DirSize, RowAccess};
use crate::backend::scan::{dot_hidden, raw::dirent};
use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Instant;

const READ_BUF_BYTES: usize = 16 * 1024;
const CANCEL_CHECK_STRIDE: u64 = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DirSizeMode {
    #[default]
    Size,
    Items {
        hidden: bool,
    },
}

impl DirSizeMode {
    pub fn from_line(line: &str) -> Self {
        match crate::json::field_str(line, "mode").as_deref() {
            Some("items") => Self::Items {
                hidden: crate::json::field_bool(line, "hidden"),
            },
            _ => Self::Size,
        }
    }

    pub fn from_folder_size(line: &str) -> Self {
        match crate::json::field_str(line, "folderSize").as_deref() {
            Some("items") => Self::Items { hidden: false },
            _ => Self::Size,
        }
    }

    pub fn is_items(self) -> bool {
        matches!(self, Self::Items { .. })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirCount {
    pub items: u64,
    pub partial: bool,
}

impl DirCount {
    pub fn into_dirsize(self) -> DirSize {
        DirSize {
            bytes: self.items,
            partial: self.partial,
        }
    }
}

/// Verify a cached count off-thread on the bounded worker before falling back to getdents64.
pub(crate) fn count_or_verify_cached(
    path: &Path,
    show_hidden: bool,
    cached: Option<CachedCount>,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> (DirCount, Option<CountStamp>) {
    if cancelled() || Instant::now() >= deadline {
        return (
            DirCount {
                items: 0,
                partial: true,
            },
            None,
        );
    }
    if let Some(cached) = cached
        && !cached.count.partial
        && stamp_matches(
            path,
            DirSizeMode::Items {
                hidden: show_hidden,
            },
            cached.stamp,
        )
    {
        return (cached.count, Some(cached.stamp));
    }
    count_children_stamped(path, show_hidden, deadline, cancelled)
}

/// Count 1st-level directory entries via non-recursive getdents64 (zero stat per child, zero recursion).
#[cfg(test)]
pub fn count_children(
    path: &Path,
    show_hidden: bool,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> DirCount {
    count_children_stamped(path, show_hidden, deadline, cancelled).0
}

pub(crate) fn count_children_stamped(
    path: &Path,
    show_hidden: bool,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> (DirCount, Option<CountStamp>) {
    count_children_in_stamped(
        path,
        show_hidden,
        deadline,
        cancelled,
        &crate::backend::iomount::mount_body(),
    )
}

#[cfg(test)]
pub(crate) fn count_children_in(
    path: &Path,
    show_hidden: bool,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
    mounts: &str,
) -> DirCount {
    count_children_in_stamped(path, show_hidden, deadline, cancelled, mounts).0
}

fn count_children_in_stamped(
    path: &Path,
    show_hidden: bool,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
    mounts: &str,
) -> (DirCount, Option<CountStamp>) {
    if cancelled() || Instant::now() >= deadline {
        return (
            DirCount {
                items: 0,
                partial: true,
            },
            None,
        );
    }
    if matches!(probe_row_access(path, mounts), RowAccess::Refuse { .. }) {
        return (
            DirCount {
                items: 0,
                partial: true,
            },
            None,
        );
    }
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (
            DirCount {
                items: 0,
                partial: true,
            },
            None,
        );
    };
    let flags =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: c_path is NUL-terminated and open takes no extra args for O_RDONLY.
    let fd = unsafe { libc::open(c_path.as_ptr(), flags) };
    if fd < 0 {
        return (
            DirCount {
                items: 0,
                partial: true,
            },
            None,
        );
    }
    // SAFETY: fd is a freshly opened valid file descriptor owned solely by this File.
    let file = unsafe { File::from_raw_fd(fd) };
    let stamp = stamp_at_fd(file.as_raw_fd(), !show_hidden);
    let hidden_names = (!show_hidden)
        .then(|| dot_hidden::read_at(file.as_raw_fd()))
        .flatten();
    let mut buf = [0u8; READ_BUF_BYTES];
    let mut items: u64 = 0;
    loop {
        if cancelled() || Instant::now() >= deadline {
            return (
                DirCount {
                    items,
                    partial: true,
                },
                None,
            );
        }
        // SAFETY: buf is writable for buf.len() bytes and file.as_raw_fd() is a live directory fd.
        let read = unsafe {
            libc::syscall(
                libc::SYS_getdents64,
                file.as_raw_fd(),
                buf.as_mut_ptr(),
                buf.len(),
            )
        };
        if read == 0 {
            return (
                DirCount {
                    items,
                    partial: false,
                },
                stamp,
            );
        }
        if read < 0 {
            match std::io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) => continue,
                _ => {
                    return (
                        DirCount {
                            items,
                            partial: true,
                        },
                        None,
                    );
                }
            }
        }
        let read = read as usize;
        if read > buf.len() {
            return (
                DirCount {
                    items,
                    partial: true,
                },
                None,
            );
        }
        let mut records = &buf[..read];
        while !records.is_empty() {
            let Some((len, _, name)) = dirent(records) else {
                return (
                    DirCount {
                        items,
                        partial: true,
                    },
                    None,
                );
            };
            let removed = records[..8] == [0; 8];
            records = &records[len..];
            let bytes = name.to_bytes();
            if removed
                || matches!(bytes, b"." | b"..")
                || (!show_hidden
                    && (bytes.first() == Some(&b'.')
                        || hidden_names
                            .as_ref()
                            .is_some_and(|names| names.contains(bytes))))
            {
                continue;
            }
            items += 1;
            if items.is_multiple_of(CANCEL_CHECK_STRIDE)
                && (cancelled() || Instant::now() >= deadline)
            {
                return (
                    DirCount {
                        items,
                        partial: true,
                    },
                    None,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "dircount_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dircount_greptile_tests.rs"]
mod greptile_tests;
