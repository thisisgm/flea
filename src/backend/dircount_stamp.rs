//! Freshness stamps and bounded cache for 1st-level folder item counts (#533).
use super::DirCount;
use crate::backend::statx::{
    self, AT_EMPTY_PATH, AT_FDCWD, AT_STATX_DONT_SYNC, AT_SYMLINK_NOFOLLOW, STATX_ROW,
};
use foldhash::HashMap;
use std::collections::VecDeque;
use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const O_PATH: i32 = 0o10000000;
const S_IFMT: u32 = 0o170000;
const S_IFDIR: u32 = 0o040000;
const S_IFREG: u32 = 0o100000;

/// Matches the GUI's 240-answer viewport cache cap so scrolling never grows backend memory unboundedly.
pub(crate) const CACHE_CAP: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryStamp {
    dev: u64,
    ino: u64,
    size: u64,
    nlink: u32,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CountStamp {
    dir: EntryStamp,
    dot_hidden: Option<EntryStamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachedCount {
    pub count: DirCount,
    pub stamp: CountStamp,
}

#[derive(Default)]
pub struct DirCountCache {
    entries: HashMap<usize, CachedCount>,
    order: VecDeque<usize>,
}

impl DirCountCache {
    pub fn get(&self, row: usize) -> Option<CachedCount> {
        self.entries.get(&row).copied()
    }

    pub fn insert(&mut self, row: usize, value: CachedCount) {
        if self.entries.insert(row, value).is_some() {
            self.order.retain(|&existing| existing != row);
        }
        self.order.push_back(row);
        while self.entries.len() > CACHE_CAP {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
    }

    pub fn remove(&mut self, row: usize) {
        if self.entries.remove(&row).is_some() {
            self.order.retain(|&existing| existing != row);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

fn entry_stamp(stat: &statx::Statx, want_kind: u32) -> Option<EntryStamp> {
    let facts = stat.facts();
    if facts.mode & S_IFMT != want_kind {
        return None;
    }
    Some(EntryStamp {
        dev: facts.dev,
        ino: facts.ino,
        size: facts.size,
        nlink: stat.links(),
        mtime: facts.mtime,
        ctime: facts.ctime,
    })
}

pub(super) fn stamp_at_fd(fd: RawFd, check_dot_hidden: bool) -> Option<CountStamp> {
    let dir_stat = statx::call(fd, c"", AT_EMPTY_PATH | AT_STATX_DONT_SYNC, STATX_ROW)?;
    if dir_stat.is_automount() {
        return None;
    }
    let dir = entry_stamp(&dir_stat, S_IFDIR)?;
    let dot_hidden = check_dot_hidden
        .then(|| {
            statx::call(
                fd,
                c".hidden",
                AT_SYMLINK_NOFOLLOW | AT_STATX_DONT_SYNC,
                STATX_ROW,
            )
            .and_then(|stat| entry_stamp(&stat, S_IFREG))
        })
        .flatten();
    Some(CountStamp { dir, dot_hidden })
}

pub(crate) fn stamp_matches(
    path: &Path,
    mode: super::DirSizeMode,
    expected: CountStamp,
) -> bool {
    let super::DirSizeMode::Items { hidden } = mode else {
        return false;
    };
    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // Stat the folder itself with AT_NO_AUTOMOUNT first so a changed or idle-automount row
    // fails closed before opening or looking below the row for .hidden.
    let Some(dir_stat) = statx::call(
        AT_FDCWD,
        &c_path,
        AT_SYMLINK_NOFOLLOW | AT_STATX_DONT_SYNC,
        STATX_ROW,
    ) else {
        return false;
    };
    if dir_stat.is_automount() || entry_stamp(&dir_stat, S_IFDIR) != Some(expected.dir) {
        return false;
    }
    if hidden {
        return expected.dot_hidden.is_none();
    }
    // O_PATH without O_DIRECTORY never triggers a final automount; re-verify the pinned fd
    // before probing .hidden relative to it, closing path-traversal automount and TOCTOU.
    // SAFETY: c_path is NUL-terminated and O_PATH takes no mode argument.
    let fd = unsafe {
        libc::openat(
            AT_FDCWD,
            c_path.as_ptr(),
            O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return false;
    }
    // SAFETY: fd is a freshly opened valid file descriptor owned solely by this File.
    let pinned = unsafe { File::from_raw_fd(fd) };
    let Some(pinned_stat) = statx::call(
        pinned.as_raw_fd(),
        c"",
        AT_EMPTY_PATH | AT_STATX_DONT_SYNC,
        STATX_ROW,
    ) else {
        return false;
    };
    if pinned_stat.is_automount() || entry_stamp(&pinned_stat, S_IFDIR) != Some(expected.dir) {
        return false;
    }
    let dot_hidden = statx::call(
        pinned.as_raw_fd(),
        c".hidden",
        AT_SYMLINK_NOFOLLOW | AT_STATX_DONT_SYNC,
        STATX_ROW,
    )
    .and_then(|stat| entry_stamp(&stat, S_IFREG));
    dot_hidden == expected.dot_hidden
}
