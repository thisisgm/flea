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

const CHILD_CHANGE: u32 = IN_MOVED_FROM | IN_MOVED_TO | IN_CREATE | IN_DELETE;
const LOST_WATCH: u32 = IN_DELETE_SELF | IN_MOVE_SELF | IN_UNMOUNT | IN_IGNORED;
const WATCH_MASK: u32 = IN_MODIFY | IN_CLOSE_WRITE | CHILD_CHANGE | IN_DELETE_SELF | IN_MOVE_SELF;

#[derive(Default)]
struct Watch {
    target: bool,
    children: Vec<OsString>,
}

pub(crate) struct Inotify {
    fd: OwnedFd,
    dirs: Vec<PathBuf>,
    watches: BTreeMap<c_int, Watch>,
}

impl Inotify {
    pub(crate) fn open(dirs: Vec<PathBuf>) -> Option<Self> {
        let fd = unsafe { inotify_init1(NONBLOCK | O_CLOEXEC) };
        let fd = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
        let mut this = Self {
            fd,
            dirs,
            watches: BTreeMap::new(),
        };
        this.rearm();
        Some(this)
    }

    pub(super) fn raw_fd(&self) -> c_int {
        self.fd.as_raw_fd()
    }

    pub(super) fn rearm(&mut self) {
        let mut watches = BTreeMap::<_, Watch>::new();
        for dir in &self.dirs {
            // Watch the nearest existing ancestor, then descend again in case a child raced arm.
            if let Some((mut parent, mut wd)) = dir
                .ancestors()
                .skip(1)
                .find_map(|path| self.add(path).map(|wd| (path.to_path_buf(), wd)))
            {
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
                    let Some(child_wd) = self.add(&parent) else {
                        break;
                    };
                    wd = child_wd;
                }
            }
            if let Some(wd) = self.add(dir) {
                watches.entry(wd).or_default().target = true;
            }
        }
        for wd in self.watches.keys().filter(|wd| !watches.contains_key(wd)) {
            unsafe { inotify_rm_watch(self.raw_fd(), *wd) };
        }
        self.watches = watches;
    }

    fn add(&self, path: &Path) -> Option<c_int> {
        let raw = CString::new(path.as_os_str().as_bytes()).ok()?;
        let wd = unsafe { inotify_add_watch(self.raw_fd(), raw.as_ptr(), WATCH_MASK | IN_ONLYDIR) };
        (wd >= 0).then_some(wd)
    }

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
                changed |= watch.target && mask & WATCH_MASK != 0;
            }
            bytes = &bytes[end..];
        }
        (changed, rearm)
    }

    pub(super) fn drain(&mut self, buf: &mut [u8]) -> io::Result<bool> {
        let (mut changed, mut rearm) = (false, false);
        for _ in 0..MAX_DRAIN_READS {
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
