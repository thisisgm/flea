// Component-by-component directory walk below a held DestDir, never following intermediate symbolic links.
use super::registry::{is_bare_fd_root, is_single_fd_leaf, split_fd_borrowed};
use crate::error::{from_io, FleaError};
use crate::oflags::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
#[cfg(test)]
use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::{Component, Path, PathBuf};

pub(crate) const SYMLINK_REFUSED: &str =
    "a folder on the path is a symbolic link, so undo refused to restore there";
const WRITE_SYMLINK_REFUSED: &str =
    "a folder on the path is a symbolic link, so nothing was written there";

const FD_ROOT: &[u8] = b"/proc/self/fd/";
const PATH_DIR_FLAGS: i32 = O_PATH | O_NOFOLLOW | O_DIRECTORY;
const READ_DIR_FLAGS: i32 = O_NOFOLLOW | O_DIRECTORY;

#[cfg(test)]
thread_local! {
    static WALKS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_take_walks() -> usize {
    WALKS.with(|count| count.replace(0))
}

fn note_walk() {
    #[cfg(test)]
    WALKS.with(|count| count.set(count.get() + 1));
}

#[derive(Debug)]
pub(crate) enum WalkError {
    Symlink,
    NotFound,
    Io(io::Error),
}

impl WalkError {
    pub(crate) fn to_write_error(&self, where_: &str, named: &Path) -> FleaError {
        let path = super::spelled(named).to_string_lossy().into_owned();
        match self {
            Self::Symlink => FleaError {
                where_: where_.to_string(),
                path,
                msg: WRITE_SYMLINK_REFUSED.to_string(),
            },
            Self::NotFound => from_io(where_, &path, &io::Error::from(ErrorKind::NotFound)),
            Self::Io(error) => from_io(where_, &path, error),
        }
    }

    pub(crate) fn into_io(self) -> io::Error {
        match self {
            Self::Symlink => io::Error::from_raw_os_error(libc::ELOOP),
            Self::NotFound => io::Error::from(ErrorKind::NotFound),
            Self::Io(error) => error,
        }
    }
}

pub(crate) enum HeldTarget<'a> {
    Direct(&'a Path),
    Pinned { dir: File, at: PathBuf },
}

impl HeldTarget<'_> {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Direct(path) => path,
            Self::Pinned { at, .. } => at,
        }
    }

    pub(crate) fn parent_path(&self) -> Option<&Path> {
        self.path().parent()
    }

    pub(crate) fn is_pinned(&self) -> bool {
        matches!(self, Self::Pinned { .. })
    }

    pub(crate) fn pinned_dir(&self) -> Option<&File> {
        match self {
            Self::Direct(_) => None,
            Self::Pinned { dir, .. } => Some(dir),
        }
    }

    pub(crate) fn into_pinned_dir(self) -> Option<File> {
        match self {
            Self::Direct(_) => None,
            Self::Pinned { dir, .. } => Some(dir),
        }
    }
}

fn fd_path(fd: RawFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{fd}"))
}

fn map_walk_error(error: io::Error) -> WalkError {
    if error.kind() == ErrorKind::NotFound {
        WalkError::NotFound
    } else if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) {
        WalkError::Symlink
    } else {
        WalkError::Io(error)
    }
}

fn open_readable_fd(fd: RawFd) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY)
        .open(fd_path(fd))
}

fn open_held_root(fd: RawFd, readable: bool) -> io::Result<File> {
    if readable {
        match open_readable_fd(fd) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {}
            other => return other,
        }
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH | O_DIRECTORY)
        .open(fd_path(fd))
}

fn open_child_dir(parent: &File, name: &OsStr, readable: bool) -> io::Result<File> {
    note_walk();
    let next = fd_path(parent.as_raw_fd()).join(name);
    if readable {
        match OpenOptions::new()
            .read(true)
            .custom_flags(READ_DIR_FLAGS)
            .open(&next)
        {
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {}
            other => return other,
        }
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(PATH_DIR_FLAGS)
        .open(next)
}

fn split_normal(rel: &Path) -> Option<Vec<&OsStr>> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(name) => parts.push(name),
            _ => return None,
        }
    }
    Some(parts)
}

// Clones the held root descriptor and counts how many parent folders sit below it.
pub(crate) fn pin_held_root(path: &Path) -> io::Result<Option<(File, usize)>> {
    let Some((fd, rest)) = split_fd_borrowed(path) else {
        return Ok(None);
    };
    let parts = split_normal(rest).ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
    let below = parts
        .len()
        .checked_sub(1)
        .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?;
    open_held_root(fd, false).map(|dir| Some((dir, below)))
}

fn walk_components(fd: RawFd, dirs: &[&OsStr]) -> Result<File, WalkError> {
    let mut dir = open_held_root(fd, false).map_err(WalkError::Io)?;
    for (idx, comp) in dirs.iter().enumerate() {
        dir = open_child_dir(&dir, comp, idx + 1 == dirs.len()).map_err(map_walk_error)?;
    }
    Ok(dir)
}

// Resolves all existing intermediate folders below a held DestDir without following symbolic links.
// Unheld paths and flat "/proc/self/fd/<fd>/<leaf>" paths return Direct with zero lock or allocation.
pub(crate) fn resolve_held_existing(path: &Path) -> Result<HeldTarget<'_>, WalkError> {
    if !path.as_os_str().as_bytes().starts_with(FD_ROOT) || is_single_fd_leaf(path) {
        return Ok(HeldTarget::Direct(path));
    }
    let Some((fd, rest)) = split_fd_borrowed(path) else {
        return Ok(HeldTarget::Direct(path));
    };
    let Some(mut parts) = split_normal(rest) else {
        return Err(WalkError::Symlink);
    };
    let Some(leaf) = parts.pop() else {
        return Err(WalkError::Io(io::Error::from(ErrorKind::InvalidInput)));
    };
    if parts.is_empty() {
        return Ok(HeldTarget::Direct(path));
    }
    let dir = walk_components(fd, &parts)?;
    let at = fd_path(dir.as_raw_fd()).join(leaf);
    Ok(HeldTarget::Pinned { dir, at })
}

// Resolves a held directory itself, walking every component below the held DestDir without following links.
pub(crate) fn resolve_held_dir(path: &Path) -> Result<HeldTarget<'_>, WalkError> {
    if !path.as_os_str().as_bytes().starts_with(FD_ROOT) || is_bare_fd_root(path) {
        return Ok(HeldTarget::Direct(path));
    }
    let Some((fd, rest)) = split_fd_borrowed(path) else {
        return Ok(HeldTarget::Direct(path));
    };
    let Some(parts) = split_normal(rest) else {
        return Err(WalkError::Symlink);
    };
    if parts.is_empty() {
        return Ok(HeldTarget::Direct(path));
    }
    let dir = walk_components(fd, &parts)?;
    let at = fd_path(dir.as_raw_fd());
    Ok(HeldTarget::Pinned { dir, at })
}

// Steps one child directory below an already-resolved parent directory without re-walking from root.
pub(crate) fn open_child_held_dir<'a>(
    parent: &HeldTarget<'_>,
    child_named: &'a Path,
    name: &OsStr,
) -> Result<HeldTarget<'a>, WalkError> {
    match parent {
        HeldTarget::Pinned { dir, .. } => {
            let next = open_child_dir(dir, name, true).map_err(map_walk_error)?;
            let at = fd_path(next.as_raw_fd());
            Ok(HeldTarget::Pinned { dir: next, at })
        }
        HeldTarget::Direct(parent_path) => {
            if !parent_path.as_os_str().as_bytes().starts_with(FD_ROOT) {
                return Ok(HeldTarget::Direct(child_named));
            }
            let Some((fd, rest)) = split_fd_borrowed(parent_path) else {
                return Ok(HeldTarget::Direct(child_named));
            };
            if rest.as_os_str().is_empty() {
                let root = open_held_root(fd, false).map_err(WalkError::Io)?;
                let next = open_child_dir(&root, name, true).map_err(map_walk_error)?;
                let at = fd_path(next.as_raw_fd());
                Ok(HeldTarget::Pinned { dir: next, at })
            } else {
                resolve_held_dir(child_named)
            }
        }
    }
}

fn open_or_create_held_parts(
    fd: RawFd,
    parts: &[&OsStr],
    leaf: &OsStr,
    mut on_dir: Option<&mut dyn FnMut(File)>,
) -> Result<(File, OsString), WalkError> {
    if parts.is_empty() {
        let dir = open_held_root(fd, true).map_err(WalkError::Io)?;
        return Ok((dir, leaf.to_os_string()));
    }
    let mut dir = open_held_root(fd, false).map_err(WalkError::Io)?;
    let mut idx = 0;
    while idx < parts.len() {
        let readable = idx + 1 == parts.len();
        match open_child_dir(&dir, parts[idx], readable) {
            Ok(next) => {
                dir = next;
                idx += 1;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => break,
            Err(error) => return Err(map_walk_error(error)),
        }
    }
    if idx < parts.len() {
        if let Some(record) = on_dir.as_deref_mut() {
            // Open the deepest existing ancestor readable before creating anything new.
            let existing = open_readable_fd(dir.as_raw_fd()).map_err(WalkError::Io)?;
            record(existing);
        }
        while idx < parts.len() {
            let next = fd_path(dir.as_raw_fd()).join(parts[idx]);
            match DirBuilder::new().mode(0o755).create(&next) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(map_walk_error(error)),
            }
            let readable = on_dir.is_some() || idx + 1 == parts.len();
            dir = open_child_dir(&dir, parts[idx], readable).map_err(map_walk_error)?;
            if let Some(record) = on_dir.as_deref_mut() {
                let copy = dir.try_clone().map_err(WalkError::Io)?;
                record(copy);
            }
            idx += 1;
        }
    }
    Ok((dir, leaf.to_os_string()))
}

// Walks existing parents below a held folder and creates missing ones component by component,
// reporting the deepest existing ancestor and every newly created ancestor in order when tracking.
pub(crate) fn open_or_create_held_parent_tracking(
    path: &Path,
    on_dir: Option<&mut dyn FnMut(File)>,
) -> Result<Option<(File, OsString)>, WalkError> {
    let Some((fd, rest)) = split_fd_borrowed(path) else {
        return Ok(None);
    };
    let Some(mut parts) = split_normal(rest) else {
        return Err(WalkError::Symlink);
    };
    let Some(leaf) = parts.pop() else {
        return Err(WalkError::Io(io::Error::from(ErrorKind::InvalidInput)));
    };
    open_or_create_held_parts(fd, &parts, leaf, on_dir).map(Some)
}

pub(crate) fn resolve_held_or_create_parent_tracking<'a>(
    path: &'a Path,
    on_dir: Option<&mut dyn FnMut(File)>,
) -> Result<HeldTarget<'a>, WalkError> {
    if !path.as_os_str().as_bytes().starts_with(FD_ROOT) || is_single_fd_leaf(path) {
        return Ok(HeldTarget::Direct(path));
    }
    let Some((fd, rest)) = split_fd_borrowed(path) else {
        return Ok(HeldTarget::Direct(path));
    };
    let Some(mut parts) = split_normal(rest) else {
        return Err(WalkError::Symlink);
    };
    let Some(leaf) = parts.pop() else {
        return Err(WalkError::Io(io::Error::from(ErrorKind::InvalidInput)));
    };
    if parts.is_empty() {
        return Ok(HeldTarget::Direct(path));
    }
    let (dir, leaf) = open_or_create_held_parts(fd, &parts, leaf, on_dir)?;
    let at = fd_path(dir.as_raw_fd()).join(leaf);
    Ok(HeldTarget::Pinned { dir, at })
}

// True when nothing sits at dst; missing or symlinked intermediate folders below a held folder also return true so put-back runs and reports refusal.
pub(crate) fn held_vacant(dst: &Path) -> bool {
    match resolve_held_existing(dst) {
        Ok(target) => {
            matches!(target.path().symlink_metadata(), Err(error) if error.kind() == ErrorKind::NotFound)
        }
        Err(WalkError::NotFound | WalkError::Symlink) => true,
        Err(WalkError::Io(_)) => false,
    }
}
