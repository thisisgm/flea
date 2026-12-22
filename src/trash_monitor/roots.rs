use super::{check_stopped, fd, ScanError};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

mod mounts;
use mounts::Mounts;

const ENTRY: u32 = fd::IN_CREATE | fd::IN_DELETE | fd::IN_MOVED_FROM | fd::IN_MOVED_TO;
const LOST: u32 = fd::IN_DELETE_SELF | fd::IN_MOVE_SELF | fd::IN_UNMOUNT | fd::IN_IGNORED;
// Omit IN_ATTRIB on home ancestors and trash leaves so sibling metadata touches never wake poll.
const WATCH: u32 = ENTRY | LOST | fd::IN_ONLYDIR;
// Keep IN_ATTRIB on Trash parents and volume roots to catch sticky-bit, owner, and mode repairs.
const WATCH_ATTRIB: u32 = WATCH | fd::IN_ATTRIB;
const STICKY_BIT: u32 = 0o1000;
const INOTIFY_BUF_BYTES: usize = 8192;
const INOTIFY_HEADER_BYTES: usize = 16;

#[derive(Clone, Copy)]
enum Symlink {
    Error,
    Skip,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Change {
    #[default]
    None,
    Scan,
    Invalidate,
}

#[derive(Default)]
struct Interest {
    entries: bool,
    home_leaf: bool,
    children: HashSet<OsString>,
}

pub(super) struct Watches {
    pub fd: OwnedFd,
    interest: HashMap<i32, Interest>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Contents {
    items: BTreeMap<(u64, u64), u64>,
    home: [Option<(u64, u64)>; 3],
}

pub(super) struct Scan {
    pub watches: Watches,
    pub contents: Contents,
}

impl Scan {
    pub fn count(&self) -> u64 {
        self.contents.items.values().sum()
    }
}

impl Watches {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            fd: fd::inotify()?,
            interest: HashMap::new(),
        })
    }

    fn interest(&mut self, dir: &File) -> io::Result<&mut Interest> {
        self.interest_with(dir, WATCH)
    }

    fn interest_with(&mut self, dir: &File, flags: u32) -> io::Result<&mut Interest> {
        let wd = fd::watch(&self.fd, dir, flags)?;
        Ok(self.interest.entry(wd).or_default())
    }

    fn child(
        &mut self,
        dir: &File,
        name: &OsStr,
        cross_mount: bool,
        symlink: Symlink,
    ) -> io::Result<Option<File>> {
        self.interest(dir)?.children.insert(name.to_owned());
        match fd::directory(Some(dir), name, cross_mount) {
            Ok(child) => Ok(Some(child)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::NotADirectory
                        | io::ErrorKind::CrossesDevices
                ) || (matches!(symlink, Symlink::Skip)
                    && error.raw_os_error() == Some(fd::ELOOP)) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn trash(
        &mut self,
        dir: &File,
        home: Option<(&Path, &Mounts)>,
        contents: &mut Contents,
        stopped: &impl Fn() -> bool,
    ) -> Result<(), ScanError> {
        self.interest_with(dir, WATCH_ATTRIB)?;
        let symlink = if home.is_some() {
            Symlink::Error
        } else {
            Symlink::Skip
        };
        for (index, name) in ["files", "info"].into_iter().enumerate() {
            check_stopped(stopped)?;
            let cross_mount = match home {
                Some((path, mounts)) => mounts.cross_mount(&path.join(name))?,
                None => false,
            };
            let Some(leaf) = self.child(dir, OsStr::new(name), cross_mount, symlink)? else {
                continue;
            };
            let interest = self.interest(&leaf)?;
            interest.entries = true;
            interest.home_leaf |= home.is_some();
            if home.is_some() || index == 0 {
                let meta = leaf.metadata()?;
                let key = (meta.dev(), meta.ino());
                if home.is_some() {
                    contents.home[index + 1] = Some(key);
                }
                if index == 0 {
                    check_stopped(stopped)?;
                    let count = count_entries(fs::read_dir(fd::dir_path(&leaf))?, stopped)?;
                    if count != 0 {
                        contents.items.insert(key, count);
                    }
                }
            }
        }
        Ok(())
    }
    fn home(
        &mut self,
        home: &Path,
        mounts: &Mounts,
        contents: &mut Contents,
        stopped: &impl Fn() -> bool,
    ) -> Result<(), ScanError> {
        let mut path = PathBuf::from("/");
        let mut dir = fd::directory(None, path.as_os_str(), true)?;
        for part in home.components().skip(1) {
            check_stopped(stopped)?;
            let Component::Normal(name) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid home Trash component",
                )
                .into());
            };
            path.push(name);
            let cross_mount = mounts.cross_mount(&path)?;
            let Some(child) = self.child(&dir, name, cross_mount, Symlink::Error)? else {
                return Ok(());
            };
            dir = child;
        }
        let meta = dir.metadata()?;
        contents.home[0] = Some((meta.dev(), meta.ino()));
        self.trash(&dir, Some((home, mounts)), contents, stopped)
    }

    fn topdir(
        &mut self,
        top: &Path,
        uid: u32,
        contents: &mut Contents,
        stopped: &impl Fn() -> bool,
    ) -> Result<(), ScanError> {
        let volume = fd::directory(None, top.as_os_str(), true)?;
        self.interest_with(&volume, WATCH_ATTRIB)?;
        let name = uid.to_string();
        let shared = self
            .child(&volume, OsStr::new(".Trash"), false, Symlink::Skip)
            .ok()
            .flatten()
            .filter(|dir| dir.metadata().is_ok_and(|meta| shared(&meta)))
            .and_then(|dir| {
                self.interest_with(&dir, WATCH_ATTRIB).ok()?;
                self.child(&dir, OsStr::new(&name), false, Symlink::Skip)
                    .ok()
                    .flatten()
            });
        check_stopped(stopped)?;
        let name = format!(".Trash-{uid}");
        let own = self
            .child(&volume, OsStr::new(&name), false, Symlink::Skip)
            .ok()
            .flatten()
            .filter(|dir| dir.metadata().is_ok_and(|meta| owned(&meta, uid)));
        for dir in [shared, own].into_iter().flatten() {
            skip_unavailable(self.trash(&dir, None, contents, stopped))?;
        }
        Ok(())
    }

    pub fn scan(
        mut self,
        home: &Path,
        body: &str,
        stopped: &impl Fn() -> bool,
    ) -> Result<Scan, ScanError> {
        check_stopped(stopped)?;
        let mounts = Mounts::new(body);
        if !mounts.has_root()
            || !home.is_absolute()
            || home.parent().is_none()
            || !mounts.safe(home)
            || mounts.needs_gio()
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported Trash mount table",
            )
            .into());
        }
        let mut contents = Contents::default();
        self.home(home, &mounts, &mut contents, stopped)?;
        let uid = crate::ipc::endpoint::uid();
        for top in mounts.topdirs(home) {
            check_stopped(stopped)?;
            // An inaccessible or disappearing secondary volume must not disable the home watch.
            skip_unavailable(self.topdir(top, uid, &mut contents, stopped))?;
        }
        check_stopped(stopped)?;
        Ok(Scan {
            watches: self,
            contents,
        })
    }

    fn event(&self, wd: i32, mask: u32, name: &[u8]) -> Change {
        if mask & fd::IN_Q_OVERFLOW != 0 {
            return Change::Invalidate;
        }
        let Some(interest) = self.interest.get(&wd) else {
            return Change::None;
        };
        if mask & LOST != 0 {
            return if interest.home_leaf {
                Change::Invalidate
            } else {
                Change::Scan
            };
        }
        if interest.entries && mask & ENTRY != 0 {
            return Change::Invalidate;
        }
        if interest.children.contains(OsStr::from_bytes(name)) {
            Change::Scan
        } else {
            Change::None
        }
    }

    pub fn read(&self) -> io::Result<Change> {
        let mut change = Change::None;
        self.drain(|wd, mask, name| change = change.max(self.event(wd, mask, name)))?;
        Ok(change)
    }

    /// Passes each event of one read to `each` and returns the bytes read, 0 when none was queued.
    fn drain(&self, mut each: impl FnMut(i32, u32, &[u8])) -> io::Result<usize> {
        let mut bytes = [0; INOTIFY_BUF_BYTES];
        let size = fd::events(&self.fd, &mut bytes)?;
        let mut input = &bytes[..size];
        // The Linux inotify header is four native-endian 32-bit fields, followed by a padded name.
        while let Some((header, tail)) = input.split_first_chunk::<INOTIFY_HEADER_BYTES>() {
            let wd = i32::from_ne_bytes([header[0], header[1], header[2], header[3]]);
            let mask = u32::from_ne_bytes([header[4], header[5], header[6], header[7]]);
            let len = u32::from_ne_bytes([header[12], header[13], header[14], header[15]]) as usize;
            let (name, rest) = tail
                .split_at_checked(len)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short inotify event"))?;
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            each(wd, mask, name);
            input = rest;
        }
        Ok(size)
    }
}

fn skip_unavailable(result: Result<(), ScanError>) -> Result<(), ScanError> {
    match result {
        Err(ScanError::Io(_)) => Ok(()),
        result => result,
    }
}

fn count_entries<T>(
    mut entries: impl Iterator<Item = io::Result<T>>,
    stopped: &impl Fn() -> bool,
) -> Result<u64, ScanError> {
    let mut count = 0;
    loop {
        check_stopped(stopped)?;
        let Some(entry) = entries.next() else {
            return Ok(count);
        };
        entry?;
        count += 1;
    }
}

// openat2 rejects symlinks and mount crossings before these checks inspect the pinned directories.
fn shared(admin: &fs::Metadata) -> bool {
    admin.is_dir() && admin.mode() & STICKY_BIT != 0
}

fn owned(dir: &fs::Metadata, uid: u32) -> bool {
    dir.is_dir() && dir.uid() == uid
}

#[cfg(test)]
mod attrib_tests;
#[cfg(test)]
mod tests;
