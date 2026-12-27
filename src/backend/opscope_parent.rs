use super::walk::{FileId, Local};
use crate::backend::{copyfile::held_path, mountinfo::MountTable};
use libc::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
use std::ffi::CString;
use std::fs::{File, Metadata, OpenOptions};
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
                if dir_id(spelling.metadata()) != Some(parent.id)
                    || dir_id(parent.descriptor.metadata()) != Some(parent.id)
                {
                    return Err(());
                }
                Ok(parent)
            }
            Self::Remote(parent) => parent.pin(),
        }
    }
}

pub(crate) struct Parent {
    _file: File,
    id: FileId,
    descriptor: PathBuf,
}

impl Parent {
    pub(super) fn hold(local: &Local<'_>) -> Result<Self, ()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(O_PATH | O_DIRECTORY | O_NOFOLLOW)
            .open(&local.canon)
            .map_err(|_| ())?;
        let parent = Self::from_file(file)?;
        if parent.id != local.id {
            return Err(());
        }
        Ok(parent)
    }

    fn from_file(file: File) -> Result<Self, ()> {
        let id = dir_id(file.metadata()).ok_or(())?;
        let descriptor = held_path(&file);
        Ok(Self {
            _file: file,
            id,
            descriptor,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.descriptor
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

    // Only the worker opens the mount. Pin its checked view before walking any further.
    fn pin(self) -> Result<Parent, ()> {
        let root = open_dir(libc::AT_FDCWD, &self.root, 0)?;
        if mount_id(&root) != Some(self.mount_id) {
            return Err(());
        }
        let file = if self.suffix.as_os_str().is_empty() {
            root
        } else {
            open_dir(root.as_raw_fd(), &self.suffix, libc::RESOLVE_NO_XDEV)?
        };
        Parent::from_file(file)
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

fn open_dir(base: i32, path: &Path, resolve: u64) -> Result<File, ()> {
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| ())?;
    // SAFETY: open_how contains integer fields, all of which accept zero.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (O_PATH | O_DIRECTORY | libc::O_CLOEXEC) as u64;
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
        return Err(());
    }
    // SAFETY: openat2 returned a new owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd as i32) })
}

fn dir_id(meta: std::io::Result<Metadata>) -> Option<FileId> {
    let meta = meta.ok()?;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}
