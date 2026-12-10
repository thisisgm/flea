use super::fd;
use crate::backend::netfs;
use crate::mount_table::{self, Mount};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

const ENTRY: u32 = fd::IN_CREATE | fd::IN_DELETE | fd::IN_MOVED_FROM | fd::IN_MOVED_TO;
const LOST: u32 = fd::IN_DELETE_SELF | fd::IN_MOVE_SELF | fd::IN_UNMOUNT | fd::IN_IGNORED;
const WATCH: u32 = ENTRY | LOST | fd::IN_ATTRIB | fd::IN_ONLYDIR;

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
        let wd = fd::watch(&self.fd, dir, WATCH)?;
        Ok(self.interest.entry(wd).or_default())
    }

    fn child(&mut self, dir: &File, name: &OsStr, cross_mount: bool) -> io::Result<Option<File>> {
        self.interest(dir)?.children.insert(name.to_owned());
        match fd::directory(Some(dir), name, cross_mount) {
            Ok(child) => Ok(Some(child)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::NotADirectory
                        | io::ErrorKind::CrossesDevices
                ) || error.raw_os_error() == Some(fd::ELOOP) =>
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
    ) -> io::Result<()> {
        for (index, name) in ["files", "info"].into_iter().enumerate() {
            let cross_mount = match home {
                Some((path, mounts)) => mounts.cross_mount(&path.join(name))?,
                None => false,
            };
            let Some(leaf) = self.child(dir, OsStr::new(name), cross_mount)? else {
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
                    let count = fs::read_dir(fd::dir_path(&leaf))?
                        .try_fold(0, |n, entry| entry.map(|_| n + 1))?;
                    if count != 0 {
                        contents.items.insert(key, count);
                    }
                }
            }
        }
        Ok(())
    }
    fn home(&mut self, home: &Path, mounts: &Mounts, contents: &mut Contents) -> io::Result<()> {
        let mut path = PathBuf::from("/");
        let mut dir = fd::directory(None, path.as_os_str(), true)?;
        for part in home.components().skip(1) {
            let Component::Normal(name) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid home Trash component",
                ));
            };
            path.push(name);
            let cross_mount = mounts.cross_mount(&path)?;
            if path == home {
                let Some(child) = self.child(&dir, name, cross_mount)? else {
                    return Ok(());
                };
                dir = child;
                break;
            }
            self.interest(&dir)?.children.insert(name.to_owned());
            match fd::directory(Some(&dir), name, cross_mount) {
                Ok(child) => dir = child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error),
            }
        }
        let meta = dir.metadata()?;
        contents.home[0] = Some((meta.dev(), meta.ino()));
        self.trash(&dir, Some((home, mounts)), contents)
    }

    fn topdir(&mut self, top: &Path, uid: u32, contents: &mut Contents) -> io::Result<()> {
        let volume = fd::directory(None, top.as_os_str(), true)?;
        let name = uid.to_string();
        let shared = self
            .child(&volume, OsStr::new(".Trash"), false)
            .ok()
            .flatten()
            .filter(|dir| dir.metadata().is_ok_and(|meta| shared(&meta)))
            .and_then(|dir| self.child(&dir, OsStr::new(&name), false).ok().flatten());
        let name = format!(".Trash-{uid}");
        let own = self
            .child(&volume, OsStr::new(&name), false)
            .ok()
            .flatten()
            .filter(|dir| dir.metadata().is_ok_and(|meta| owned(&meta, uid)));
        for dir in [shared, own].into_iter().flatten() {
            let _ = self.trash(&dir, None, contents);
        }
        Ok(())
    }

    pub fn scan(mut self, home: &Path, body: &str) -> io::Result<Scan> {
        let mounts = Mounts::new(body);
        if !mounts.0.contains_key(Path::new("/"))
            || !home.is_absolute()
            || home.parent().is_none()
            || !mounts.safe(home)
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported home Trash path",
            ));
        }
        let mut contents = Contents::default();
        self.home(home, &mounts, &mut contents)?;
        let uid = crate::ipc::endpoint::uid();
        for top in mounts.topdirs(home) {
            // An inaccessible or disappearing secondary volume must not disable the home watch.
            let _ = self.topdir(top, uid, &mut contents);
        }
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
        let mut bytes = [0; 8192];
        let size = fd::events(&self.fd, &mut bytes)?;
        let mut input = &bytes[..size];
        let mut change = Change::None;
        // The Linux inotify header is four native-endian 32-bit fields, followed by a padded name.
        while let Some((header, tail)) = input.split_first_chunk::<16>() {
            let wd = i32::from_ne_bytes(header[0..4].try_into().unwrap());
            let mask = u32::from_ne_bytes(header[4..8].try_into().unwrap());
            let len = u32::from_ne_bytes(header[12..16].try_into().unwrap()) as usize;
            let (name, rest) = tail
                .split_at_checked(len)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short inotify event"))?;
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            change = change.max(self.event(wd, mask, name));
            input = rest;
        }
        Ok(change)
    }
}

// openat2 rejects symlinks and mount crossings before these checks inspect the pinned directories.
fn shared(admin: &fs::Metadata) -> bool {
    admin.is_dir() && admin.mode() & 0o1000 != 0
}

fn owned(dir: &fs::Metadata, uid: u32) -> bool {
    dir.is_dir() && dir.uid() == uid
}

struct Mounts<'a>(BTreeMap<PathBuf, Mount<'a>>);

impl<'a> Mounts<'a> {
    fn new(body: &'a str) -> Self {
        Self(
            mount_table::entries(body)
                .map(|mount| (mount.point.clone(), mount))
                .collect(),
        )
    }

    fn safe(&self, path: &Path) -> bool {
        !path.ancestors().any(|parent| {
            self.0
                .get(parent)
                .is_some_and(|mount| netfs::inotify_blind(mount.kind) || mount.kind == "autofs")
        })
    }

    fn cross_mount(&self, path: &Path) -> io::Result<bool> {
        if !self.safe(path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unwatchable Trash mount",
            ));
        }
        Ok(self.0.contains_key(path))
    }

    fn topdirs(&self, home: &Path) -> Vec<&Path> {
        let mut used = HashSet::new();
        for path in [home.to_path_buf(), home.join("files")] {
            if let Some(mount) = path.ancestors().find_map(|path| self.0.get(path)) {
                used.insert(mount.device);
            }
        }
        // Prefer the filesystem root over a block-backed Btrfs subvolume of the same device.
        let mut records: Vec<_> = self.0.values().collect();
        records.sort_by_key(|mount| mount.root != Path::new("/"));
        records
            .into_iter()
            .filter(|mount| {
                let real_root = mount.root == Path::new("/")
                    || (mount.kind == "btrfs" && mount.source.starts_with("/dev/"));
                real_root
                    && local(mount.kind)
                    && !["/", "/dev", "/proc", "/sys"].iter().any(|path| {
                        mount.point == Path::new(path)
                            || (*path != "/" && mount.point.starts_with(path))
                    })
                    && self.safe(&mount.point)
                    && used.insert(mount.device)
            })
            .map(|mount| mount.point.as_path())
            .collect()
    }
}

fn local(kind: &str) -> bool {
    !matches!(
        kind,
        "autofs"
            | "binfmt_misc"
            | "bpf"
            | "bdev"
            | "configfs"
            | "debugfs"
            | "devpts"
            | "devtmpfs"
            | "efivarfs"
            | "fusectl"
            | "hugetlbfs"
            | "mqueue"
            | "nsfs"
            | "overlay"
            | "pipefs"
            | "proc"
            | "pstore"
            | "ramfs"
            | "resctrl"
            | "rootfs"
            | "rpc_pipefs"
            | "securityfs"
            | "selinuxfs"
            | "smackfs"
            | "sockfs"
            | "sysfs"
            | "tmpfs"
            | "tracefs"
    ) && !kind.starts_with("cgroup")
}

#[cfg(test)]
mod tests;
