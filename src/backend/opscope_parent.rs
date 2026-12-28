use super::walk::{FileId, Local};
use crate::backend::{mountinfo::MountTable, opsreq::destdir::{DestDir, DEST_REPLACED}, undo::ItemIdentity};
use libc::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
use std::ffi::{CString, OsStr};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(crate) const CHANGED: &str = "the destination directory changed";

pub(crate) enum Admission {
    Local(Parent),
    Remote(RemoteParent),
}

impl Admission {
    pub(crate) fn worker_mount(&self) -> Option<PathBuf> {
        match self {
            Self::Local(_) => None,
            Self::Remote(parent) => Some(parent.key.clone()),
        }
    }

    pub(crate) fn pin(self, spelling: &Path) -> Result<Parent, ()> {
        match self {
            Self::Local(parent) => {
                let leads = |path: &Path| path.metadata().is_ok_and(|meta| dir_id(&meta) == Some(parent.id));
                if !leads(spelling) || !leads(parent.path()) {
                    return Err(());
                }
                Ok(parent)
            }
            Self::Remote(parent) => parent.pin(),
        }
    }

    // A pair a request gives for its folder must match the folder that was pinned. A server's name is not looked up
    // again for that: its folder was opened without following a link.
    pub(crate) fn pin_shown(self, spelling: &Path, shown: Option<FileId>) -> Result<Parent, &'static str> {
        let local = matches!(self, Self::Local(_));
        let pinned = self.pin(spelling);
        let Some(shown) = shown else { return pinned.map_err(|()| CHANGED) };
        let stands = || !local || spelling.symlink_metadata().is_ok_and(|meta| dir_id(&meta) == Some(shown));
        pinned.ok().filter(|parent| parent.id == shown && stands()).ok_or(DEST_REPLACED)
    }
}

// The folder an admitted write goes to, held open and still known by the name its mount rules read.
pub(crate) struct Parent {
    dir: DestDir,
    id: FileId,
}

impl Parent {
    pub(super) fn hold(local: &Local<'_>) -> Result<Self, ()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH | O_DIRECTORY | O_NOFOLLOW)
            .open(&local.canon)
            .map_err(|_| ())?;
        let parent = Self::from_file(file, &local.canon)?;
        if parent.id != local.id {
            return Err(());
        }
        Ok(parent)
    }

    fn from_file(file: File, shown: &Path) -> Result<Self, ()> {
        let meta = file.metadata().map_err(|_| ())?;
        let id = dir_id(&meta).ok_or(())?;
        Ok(Self {
            dir: DestDir::taken(file, &ItemIdentity::record(&meta), shown),
            id,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.at()
    }
}

pub(crate) struct RemoteParent {
    key: PathBuf,
    root: PathBuf,
    suffix: PathBuf,
    mount_id: u32,
}

impl RemoteParent {
    pub(super) fn checked(path: &Path, table: &MountTable) -> Result<Self, ()> {
        let mount = table.scope_enclosing(path).ok_or(())?;
        let depth = mount.mount().components().count();
        // Keep the requested spelling, including folded mount-point names.
        let mut parts = path.components();
        let root = parts.by_ref().take(depth).collect();
        Ok(Self {
            key: table.classify_resolved(path).0.into_owned(),
            root,
            suffix: parts.as_path().to_path_buf(),
            mount_id: mount.scope_id(),
        })
    }

    pub(super) fn mount(&self) -> (PathBuf, u32) {
        (self.key.clone(), self.mount_id)
    }

    // Only the worker opens the mount. Pin its checked view before walking any further.
    fn pin(self) -> Result<Parent, ()> {
        Parent::from_file(self.open()?, &self.root.join(&self.suffix))
    }

    // Also only for a worker: the checked folder held open for a transfer, under the name its job gave it.
    pub(super) fn hold(&self, shown: &Path) -> Result<DestDir, ()> {
        Parent::from_file(self.open()?, shown).map(|parent| parent.dir)
    }

    fn open(&self) -> Result<File, ()> {
        let root = self.open_root()?;
        if self.suffix.as_os_str().is_empty() {
            return Ok(root);
        }
        self.open_suffix(&root).map_err(|_| ())
    }

    fn open_root(&self) -> Result<File, ()> {
        let root = open_at(libc::AT_FDCWD, &self.root, O_DIRECTORY, 0).map_err(|_| ())?;
        (mount_id(&root) == Some(self.mount_id)).then_some(root).ok_or(())
    }

    fn open_suffix(&self, root: &File) -> io::Result<File> {
        #[cfg(test)]
        super::round6_tests::suffix_open(&self.root.join(&self.suffix));
        open_at(root.as_raw_fd(), &self.suffix, O_DIRECTORY, libc::RESOLVE_NO_XDEV)
    }
}

fn mount_id(file: &File) -> Option<u32> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd())).ok()?;
    info.lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))?
        .trim()
        .parse()
        .ok()
}

// What a held folder has under this name on its own mount; None where a mount covers the name.
pub(super) fn leaf_in(folder: &DestDir, name: &OsStr) -> Option<Metadata> {
    open_at(folder.fd(), Path::new(name), O_NOFOLLOW, libc::RESOLVE_NO_XDEV).ok()?.metadata().ok()
}

fn open_at(base: i32, path: &Path, flags: i32, resolve: u64) -> io::Result<File> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: open_how contains integer fields, all of which accept zero.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (O_PATH | flags | libc::O_CLOEXEC) as u64;
    how.resolve = resolve | libc::RESOLVE_NO_SYMLINKS;
    // SAFETY: The directory fd is live or AT_FDCWD, and the kernel reads a NUL-terminated path and initialized open_how.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            base,
            path.as_ptr(),
            &how,
            size_of::<libc::open_how>(),
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat2 returned a new owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

fn dir_id(meta: &Metadata) -> Option<FileId> {
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}
