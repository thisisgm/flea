use crate::backend::{inotifyburst::each_named, watch::*};
use std::{
    collections::BTreeMap,
    ffi::{CString, OsString},
    fs::{self, File},
    io::{self, Read},
    os::fd::{AsRawFd, FromRawFd, RawFd},
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

const MASK: u32 = IN_ATTRIB
    | IN_CLOSE_WRITE
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_MOVE_SELF;
const RETRY: Duration = Duration::from_millis(500);
const MAX_SYMLINK_DEPTH: usize = 40;
const INOTIFY_BUF_BYTES: usize = 8192;

unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, path: *const std::ffi::c_char, mask: u32) -> i32;
}

#[derive(Default)]
pub(super) struct Watch {
    armed: Option<Armed>,
    retry: Option<Instant>,
}
impl Watch {
    pub fn arm(&mut self, inputs: &[PathBuf]) {
        self.armed = Armed::new(inputs).ok();
        self.retry = self.armed.is_none().then(|| Instant::now() + RETRY);
    }

    pub fn fd(&self) -> RawFd {
        self.armed
            .as_ref()
            .map_or(-1, |watch| watch.file.as_raw_fd())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.retry
    }

    // Rearm before re-reading, so later changes queue another wake while the caller reads.
    pub fn changed(&mut self, inputs: &[PathBuf]) -> bool {
        let changed = self.retry.is_some_and(|at| Instant::now() >= at)
            || self
                .armed
                .as_mut()
                .is_some_and(|watch| watch.changed().unwrap_or(true));
        if changed {
            self.arm(inputs);
        }
        changed
    }
}

struct Armed {
    file: File,
    filters: BTreeMap<i32, Vec<OsString>>,
}
impl Armed {
    fn new(inputs: &[PathBuf]) -> io::Result<Self> {
        // SAFETY: These are valid Linux inotify flags, and failure is checked before adopting the fd.
        let fd = unsafe { inotify_init1(IN_CLOEXEC | IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut watch = Self {
            // SAFETY: inotify_init1 returned an open fd exclusively owned by this File.
            file: unsafe { File::from_raw_fd(fd) },
            filters: BTreeMap::new(),
        };
        for input in inputs.iter().filter(|path| !path.as_os_str().is_empty()) {
            let mut at = PathBuf::new();
            let mut links = MAX_SYMLINK_DEPTH;
            if watch.walk(&std::path::absolute(input)?, &mut at, &mut links)? {
                watch.add(&at, OsString::new(), IN_ONLYDIR)?;
            }
        }
        Ok(watch)
    }

    // Watch the name in its parent before following it, including intermediate symlinks and missing components.
    fn walk(&mut self, input: &Path, at: &mut PathBuf, links: &mut usize) -> io::Result<bool> {
        for component in input.components() {
            match component {
                Component::RootDir => *at = PathBuf::from("/"),
                Component::CurDir => {}
                Component::ParentDir => {
                    at.pop();
                }
                Component::Prefix(_) => unreachable!("Linux paths have no prefix"),
                Component::Normal(name) => {
                    self.add(at, name.to_owned(), IN_ONLYDIR)?;
                    at.push(name);
                    let meta = match fs::symlink_metadata(&*at) {
                        Ok(meta) => meta,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                        Err(error) => return Err(error),
                    };
                    if meta.file_type().is_symlink() {
                        *links = links
                            .checked_sub(1)
                            .ok_or_else(|| io::Error::other("too many symlinks"))?;
                        let target = fs::read_link(&*at)?;
                        at.pop();
                        if !self.walk(&target, at, links)? {
                            return Ok(false);
                        }
                    } else if !meta.is_dir() {
                        if meta.is_file() {
                            self.add(at, OsString::new(), IN_DONT_FOLLOW)?;
                        }
                        return Ok(false);
                    }
                }
            }
        }
        Ok(true)
    }

    fn add(&mut self, path: &Path, filter: OsString, flags: u32) -> io::Result<()> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: The inotify fd and the NUL-terminated pathname are live throughout the call.
        let wd = unsafe { inotify_add_watch(self.file.as_raw_fd(), name.as_ptr(), MASK | flags) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        let filters = self.filters.entry(wd).or_default();
        if !filters.contains(&filter) {
            filters.push(filter);
        }
        Ok(())
    }

    fn changed(&mut self) -> io::Result<bool> {
        let mut buffer = [0; INOTIFY_BUF_BYTES];
        loop {
            match self.file.read(&mut buffer) {
                Ok(count) if count > 0 => {
                    let mut changed = false;
                    each_named(&buffer[..count], |wd, mask, name| {
                        changed |= mask & IN_Q_OVERFLOW != 0
                            || (mask & IN_IGNORED != 0)
                            || self.filters.get(&wd).is_some_and(|filters| {
                                name.is_empty()
                                    || filters.iter().any(|filter| {
                                        filter.is_empty() || filter.as_bytes() == name
                                    })
                            });
                    });
                    if changed {
                        return Ok(true);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(error) => return Err(error),
                Ok(_) => return Err(io::ErrorKind::UnexpectedEof.into()),
            }
        }
    }
}
