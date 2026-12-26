//! Non-triggering metadata and pinned directory opens for folder-size walks.
#[cfg(test)]
use crate::backend::copyfile::held_path;
use crate::backend::statx::{
    self, Statx, AT_EMPTY_PATH, AT_FDCWD, AT_STATX_DONT_SYNC, AT_SYMLINK_NOFOLLOW, STATX_LEN,
};
#[cfg(test)]
use std::ffi::OsStr;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const STATX_BASIC_STATS: u32 = 0x7ff;
const STATX_MNT_ID: u32 = 0x1000;
const STATX_ATTR_AUTOMOUNT: u64 = 0x1000;
const O_PATH: i32 = 0o10000000;
// Type, link count, inode and size, without which a walk cannot count an entry.
const STATX_REQUIRED: u32 = STATX_TYPE | STATX_NLINK | STATX_INO | STATX_SIZE;
const STATX_TYPE: u32 = 0x1;
const STATX_NLINK: u32 = 0x4;
const STATX_INO: u32 = 0x100;
const STATX_SIZE: u32 = 0x200;
const S_IFMT: u16 = 0o170000;
const S_IFDIR: u16 = 0o040000;
const S_IFREG: u16 = 0o100000;
// Byte offsets into struct statx from include/uapi/linux/stat.h, identical on x86_64 and arm64.
const STX_MASK: usize = 0;
const STX_ATTRIBUTES: usize = 8;
const STX_NLINK: usize = 16;
const STX_MODE: usize = 28;
const STX_INO: usize = 32;
const STX_SIZE: usize = 40;
const STX_ATTRIBUTES_MASK: usize = 56;
const STX_MNT_ID: usize = 144;

pub(in crate::backend) type Identity = (u64, u64, Option<u64>);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub nlink: u64,
    pub mount: Option<u64>,
    pub automount: bool,
    kind: u16,
}

impl Entry {
    pub fn identity(&self) -> Identity {
        (self.dev, self.ino, self.mount)
    }

    pub fn is_dir(&self) -> bool {
        self.kind == S_IFDIR
    }

    pub fn is_file(&self) -> bool {
        self.kind == S_IFREG
    }
}

pub(crate) fn at(path: &Path) -> Option<Entry> {
    probe(path, false)
}

pub(super) fn probe(path: &Path, sync: bool) -> Option<Entry> {
    #[cfg(test)]
    fake::count_probe();
    let flags = if sync { 0 } else { AT_STATX_DONT_SYNC };
    let entry = query(
        AT_FDCWD,
        &CString::new(path.as_os_str().as_bytes()).ok()?,
        flags,
    )?;
    #[cfg(test)]
    let entry = fake::apply(path, entry);
    Some(entry)
}

pub(in crate::backend) fn of(dir: &File) -> Option<Entry> {
    let entry = query(dir.as_raw_fd(), c"", AT_EMPTY_PATH | AT_STATX_DONT_SYNC)?;
    #[cfg(test)]
    let entry = fake::apply_held(dir, entry);
    Some(entry)
}

pub(in crate::backend) fn child(dir: &File, name: &CStr, sync: bool) -> Option<Entry> {
    let flags = if sync { 0 } else { AT_STATX_DONT_SYNC };
    let entry = query(dir.as_raw_fd(), name, flags)?;
    #[cfg(test)]
    let entry = fake::apply_child(dir, OsStr::from_bytes(name.to_bytes()), entry);
    Some(entry)
}

fn query(fd: i32, path: &CStr, extra: i32) -> Option<Entry> {
    query_with(fd, path, extra, statx::call)
}

// The test seam: call is statx::call, or statx::call_with over a fake syscall, which adds AT_NO_AUTOMOUNT.
fn query_with(
    fd: i32,
    path: &CStr,
    extra: i32,
    call: impl FnOnce(i32, &CStr, i32, u32) -> Option<Statx>,
) -> Option<Entry> {
    let mask = STATX_BASIC_STATS | STATX_MNT_ID;
    decode(&call(fd, path, AT_SYMLINK_NOFOLLOW | extra, mask)?.0)
}

// Sample input: the 256-byte buffer statx(2) filled, read at the STX_* offsets; statx::device packs the device.
fn decode(bytes: &[u8; STATX_LEN]) -> Option<Entry> {
    let u32_at = |at: usize| u32::from_ne_bytes(std::array::from_fn(|i| bytes[at + i]));
    let u64_at = |at: usize| u64::from_ne_bytes(std::array::from_fn(|i| bytes[at + i]));
    let mask = u32_at(STX_MASK);
    // An unavailable required field leaves a partial total rather than a guessed one.
    if mask & STATX_REQUIRED != STATX_REQUIRED {
        return None;
    }
    Some(Entry {
        dev: statx::device(bytes),
        ino: u64_at(STX_INO),
        size: u64_at(STX_SIZE),
        nlink: u32_at(STX_NLINK) as u64,
        mount: (mask & STATX_MNT_ID != 0).then(|| u64_at(STX_MNT_ID)),
        automount: u64_at(STX_ATTRIBUTES) & u64_at(STX_ATTRIBUTES_MASK) & STATX_ATTR_AUTOMOUNT != 0,
        kind: u16::from_ne_bytes([bytes[STX_MODE], bytes[STX_MODE + 1]]) & S_IFMT,
    })
}

// O_PATH without O_DIRECTORY never triggers the final automount (O_DIRECTORY would); the checks below refuse the rest.
pub(in crate::backend) fn open_same(path: &Path, expected: Identity) -> Option<File> {
    open_same_at(
        AT_FDCWD,
        &CString::new(path.as_os_str().as_bytes()).ok()?,
        expected,
    )
}

pub(in crate::backend) fn open_same_at(fd: i32, name: &CStr, expected: Identity) -> Option<File> {
    let pinned = open_at(fd, name, O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC)?;
    let entry = of(&pinned)?;
    if entry.automount || !entry.is_dir() || entry.identity() != expected {
        return None;
    }
    Some(pinned)
}

fn open_at(fd: i32, name: &CStr, flags: i32) -> Option<File> {
    // SAFETY: name is NUL-terminated and none of these flags requires a mode argument.
    let fd = unsafe { libc::openat(fd, name.as_ptr(), flags) };
    // SAFETY: openat returned a new owned non-negative file descriptor.
    (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
}

pub(in crate::backend) fn readable(dir: &File) -> Option<File> {
    let mut buf = [0; 32];
    open_at(
        AT_FDCWD,
        held(dir, false, &mut buf),
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
    )
}

// The fd stays live through the caller's use of its procfs name.
pub(in crate::backend) fn held<'a>(dir: &File, dot: bool, buf: &'a mut [u8; 32]) -> &'a CStr {
    let prefix = b"/proc/self/fd/";
    let mut fd = dir.as_raw_fd() as u32;
    let mut digits = [0u8; 10];
    let mut first = digits.len();
    loop {
        first -= 1;
        digits[first] = b'0' + (fd % 10) as u8;
        fd /= 10;
        if fd == 0 {
            break;
        }
    }
    let end = prefix.len() + digits.len() - first;
    buf[..prefix.len()].copy_from_slice(prefix);
    buf[prefix.len()..end].copy_from_slice(&digits[first..]);
    let suffix: &[u8] = if dot { b"/.\0" } else { b"\0" };
    buf[end..end + suffix.len()].copy_from_slice(suffix);
    CStr::from_bytes_with_nul(&buf[..end + suffix.len()]).expect("decimal fd")
}

#[cfg(test)]
#[path = "dirsizestat_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::{cell::RefCell, path::PathBuf};

    type Mount = (PathBuf, bool, Option<u64>);
    thread_local! {
        static MOUNT: RefCell<Option<Mount>> = const { RefCell::new(None) };
        static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub fn count_probe() {
        PROBES.with(|count| count.set(count.get() + 1));
    }

    pub fn reset_probes() {
        PROBES.with(|count| count.set(0));
    }

    pub fn probes() -> usize {
        PROBES.with(|count| count.get())
    }

    pub struct Guard(Option<Mount>);
    impl Drop for Guard {
        fn drop(&mut self) {
            MOUNT.with(|mount| *mount.borrow_mut() = self.0.take());
        }
    }

    pub fn active() -> bool {
        MOUNT.with(|mount| mount.borrow().is_some())
    }

    pub fn mount(path: &Path, automount: bool, id: Option<u64>) -> Guard {
        Guard(MOUNT.with(|mount| mount.replace(Some((path.to_path_buf(), automount, id)))))
    }

    pub fn apply(path: &Path, mut entry: Entry) -> Entry {
        MOUNT.with(|mount| {
            if let Some((at, automount, id)) = &*mount.borrow()
                && path == at
            {
                entry.automount = *automount;
                entry.mount = id.or(entry.mount);
            }
        });
        entry
    }

    pub fn apply_held(dir: &File, entry: Entry) -> Entry {
        if MOUNT.with(|mount| mount.borrow().is_some())
            && let Ok(path) = std::fs::read_link(held_path(dir))
        {
            return apply(&path, entry);
        }
        entry
    }

    pub fn apply_child(dir: &File, name: &OsStr, entry: Entry) -> Entry {
        if MOUNT.with(|mount| mount.borrow().is_some())
            && let Ok(path) = std::fs::read_link(held_path(dir))
        {
            return apply(&path.join(name), entry);
        }
        entry
    }
}
