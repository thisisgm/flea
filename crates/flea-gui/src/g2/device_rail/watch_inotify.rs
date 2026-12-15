//! Watch runtime directories and the parent entries that can create or replace them.
use super::{
    sys::{NONBLOCK, O_CLOEXEC},
    MAX_DRAIN_READS,
};
use std::{
    collections::BTreeMap,
    ffi::{c_char, c_int, c_void, CString, OsStr, OsString},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
};

// SAFETY: The declarations match the Linux C ABI for read and the inotify functions.
unsafe extern "C" {
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
}

const IN_MODIFY: u32 = 0x0002;
const IN_CLOSE_WRITE: u32 = 0x0008;
const IN_MOVED_FROM: u32 = 0x0040;
const IN_MOVED_TO: u32 = 0x0080;
const IN_CREATE: u32 = 0x0100;
const IN_DELETE: u32 = 0x0200;
const IN_DELETE_SELF: u32 = 0x0400;
const IN_MOVE_SELF: u32 = 0x0800;
const IN_UNMOUNT: u32 = 0x2000;
const IN_Q_OVERFLOW: u32 = 0x4000;
const IN_IGNORED: u32 = 0x8000;
const IN_ONLYDIR: u32 = 0x0100_0000;
const IN_MASK_ADD: u32 = 1 << 29;

const CHILD_CHANGE: u32 = IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE;
const LOST_WATCH: u32 = IN_DELETE_SELF | IN_MOVE_SELF | IN_UNMOUNT | IN_IGNORED;
const PARENT_MASK: u32 = CHILD_CHANGE | IN_DELETE_SELF | IN_MOVE_SELF;
const TARGET_MASK: u32 = PARENT_MASK | IN_MODIFY | IN_CLOSE_WRITE;

#[derive(Default)]
struct Watch {
    target: bool,
    children: Vec<OsString>,
}

pub(crate) struct Inotify {
    fd: OwnedFd,
    dirs: Vec<PathBuf>,
    watches: BTreeMap<c_int, Watch>,
    complete: bool,
}

impl Inotify {
    pub(crate) fn open(dirs: Vec<PathBuf>) -> Option<Self> {
        // SAFETY: inotify_init1 takes only the supported nonblocking and close-on-exec flags.
        let fd = unsafe { inotify_init1(NONBLOCK | O_CLOEXEC) };
        let fd = (fd >= 0).then(|| {
            // SAFETY: A successful inotify_init1 returns a fresh descriptor owned by the caller.
            unsafe { OwnedFd::from_raw_fd(fd) }
        })?;
        let mut this = Self {
            fd,
            dirs,
            watches: BTreeMap::new(),
            complete: false,
        };
        this.rearm();
        Some(this)
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.complete && !self.dirs.is_empty()
    }

    pub(super) fn raw_fd(&self) -> c_int {
        self.fd.as_raw_fd()
    }

    pub(crate) fn rearm(&mut self) {
        let mut watches = BTreeMap::<_, Watch>::new();
        let mut complete = true;
        for dir in &self.dirs {
            let mut parent_armed = false;
            // Watch the nearest existing ancestor, then descend again in case a child raced arm.
            if let Some((mut parent, mut wd)) = dir.ancestors().skip(1).find_map(|path| {
                self.add(path, PARENT_MASK)
                    .map(|wd| (path.to_path_buf(), wd))
            }) {
                parent_armed = true;
                let mut suffix = dir
                    .strip_prefix(&parent)
                    .into_iter()
                    .flat_map(Path::iter)
                    .peekable();
                while let Some(child) = suffix.next() {
                    watches
                        .entry(wd)
                        .or_default()
                        .children
                        .push(child.to_os_string());
                    if suffix.peek().is_none() {
                        break;
                    }
                    parent.push(child);
                    let Some(child_wd) = self.add(&parent, PARENT_MASK) else {
                        if parent.exists() {
                            parent_armed = false;
                        }
                        break;
                    };
                    wd = child_wd;
                }
            }
            if let Some(wd) = self.add(dir, TARGET_MASK) {
                watches.entry(wd).or_default().target = true;
            } else if dir.exists() || !parent_armed {
                complete = false;
            }
        }
        for wd in self.watches.keys().filter(|wd| !watches.contains_key(wd)) {
            // SAFETY: The inotify descriptor stays open and wd is passed by value.
            unsafe { inotify_rm_watch(self.raw_fd(), *wd) };
        }
        self.watches = watches;
        self.complete = complete;
    }

    fn add(&self, path: &Path, mask: u32) -> Option<c_int> {
        let raw = CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: fd stays open and raw outlives the call; IN_MASK_ADD preserves a target mask on an ancestor inode.
        let wd = unsafe {
            inotify_add_watch(self.raw_fd(), raw.as_ptr(), mask | IN_ONLYDIR | IN_MASK_ADD)
        };
        (wd >= 0).then_some(wd)
    }

    // Sample input: inotify_event { wd: 1, mask: IN_CREATE, cookie: 0, len: 16 } and a padded name.
    fn changes(&self, mut bytes: &[u8]) -> (bool, bool) {
        const HEADER: usize = 16;
        let (mut changed, mut rearm) = (false, false);
        while let Some(header) = bytes.get(..HEADER) {
            let wd = c_int::from_ne_bytes([header[0], header[1], header[2], header[3]]);
            let mask = u32::from_ne_bytes([header[4], header[5], header[6], header[7]]);
            let len = u32::from_ne_bytes([header[12], header[13], header[14], header[15]]) as usize;
            let Some(end) = HEADER.checked_add(len).filter(|&end| end <= bytes.len()) else {
                break;
            };
            if mask & IN_Q_OVERFLOW != 0 {
                rearm = true;
            }
            if let Some(watch) = self.watches.get(&wd) {
                let name = &bytes[HEADER..end];
                let name =
                    OsStr::from_bytes(name.splitn(2, |&b| b == 0).next().unwrap_or_default());
                rearm |= mask & LOST_WATCH != 0
                    || (mask & CHILD_CHANGE != 0
                        && watch.children.iter().any(|child| child == name));
                changed |= watch.target && mask & TARGET_MASK != 0;
            }
            bytes = &bytes[end..];
        }
        (changed, rearm)
    }

    pub(super) fn drain(&mut self, buf: &mut [u8]) -> io::Result<bool> {
        let (mut changed, mut rearm) = (false, false);
        for _ in 0..MAX_DRAIN_READS {
            // SAFETY: The inotify descriptor stays open and buf is writable for buf.len() bytes.
            let n = unsafe { read(self.raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                let error = io::Error::last_os_error();
                match error.kind() {
                    io::ErrorKind::Interrupted => continue,
                    io::ErrorKind::WouldBlock => break,
                    _ => return Err(error),
                }
            }
            if n == 0 {
                break;
            }
            let (got_change, needs_rearm) = self.changes(&buf[..n as usize]);
            changed |= got_change;
            rearm |= needs_rearm;
        }
        if rearm {
            self.rearm();
        }
        Ok(changed || rearm)
    }
}

#[cfg(test)]
mod tests {
    use super::{Inotify, IN_CLOSE_WRITE, IN_MODIFY, PARENT_MASK, TARGET_MASK};
    use crate::g2::device_rail::watch_tests::TempDir;
    use std::os::unix::fs::MetadataExt;

    const IN_ATTRIB: u32 = 0x0004;

    #[test]
    fn parent_watch_only_subscribes_to_entry_changes_and_replacement() {
        let root = TempDir::new("parent-mask");
        let target = root.0.join("gvfs");
        std::fs::create_dir(&target).unwrap();
        let inotify = Inotify::open(vec![target]).unwrap();
        let info =
            std::fs::read_to_string(format!("/proc/self/fdinfo/{}", inotify.raw_fd())).unwrap();
        // Sample input: inotify wd:2 ino:1a2b sdev:800001 mask:fce ignored_mask:0
        let mut masks: Vec<_> = info
            .split_whitespace()
            .filter_map(|field| field.strip_prefix("mask:"))
            .map(|mask| u32::from_str_radix(mask, 16).unwrap())
            .collect();
        masks.sort_unstable();
        assert_eq!(masks, [PARENT_MASK, TARGET_MASK]);
        assert_eq!(
            masks[0] & (IN_MODIFY | IN_ATTRIB | IN_CLOSE_WRITE),
            0,
            "parent ignores writes and attributes"
        );
    }

    #[test]
    fn adding_a_parent_watch_preserves_its_target_mask() {
        let root = TempDir::new("nested-mask");
        let parent = root.0.join("a");
        let child = parent.join("b");
        std::fs::create_dir_all(&child).unwrap();
        let inode = format!("ino:{:x}", std::fs::metadata(&parent).unwrap().ino());
        let inotify = Inotify::open(vec![parent, child]).unwrap();
        let info =
            std::fs::read_to_string(format!("/proc/self/fdinfo/{}", inotify.raw_fd())).unwrap();
        // Sample input: inotify wd:2 ino:1a2b sdev:800001 mask:fce ignored_mask:0
        let mask = info
            .lines()
            .find(|line| line.split_whitespace().any(|field| field == inode))
            .and_then(|line| {
                line.split_whitespace()
                    .find_map(|field| field.strip_prefix("mask:"))
            })
            .and_then(|mask| u32::from_str_radix(mask, 16).ok())
            .unwrap();
        let writes = IN_MODIFY | IN_CLOSE_WRITE;
        assert_eq!(mask & writes, writes);
    }
}
