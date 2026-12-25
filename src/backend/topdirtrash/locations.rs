// Mount Trash directories are opened without following links and held while their entries are used.
use super::*;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

// S_ISVTX: the Trash specification requires it on an administrator's $topdir/.Trash.
const STICKY_BIT: u32 = 0o1000;

pub(super) struct Location {
    pub top: PathBuf,
    pub root: PathBuf,
    pub dev: u64,
    pub volume: File,
    pub files: File,
    pub info: File,
}

pub(super) fn fd_path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

pub(super) fn open_dir_nofollow(path: &Path) -> std::io::Result<(File, u64)> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_DIRECTORY)
        .open(path)?;
    let meta = dir.metadata()?;
    Ok((dir, meta.dev()))
}

fn open_io(path: &Path, private: bool, answered: &dyn Fn()) -> std::io::Result<Option<(File, u64)>> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_DIRECTORY)
        .open(path)?;
    answered();
    let meta = dir.metadata()?;
    answered();
    let allowed = !private
        || (meta.uid() == crate::backend::manifestdir::current_uid() && meta.mode() & 0o077 == 0);
    Ok(allowed.then_some((dir, meta.dev())))
}

fn open(path: &Path, private: bool, answered: &dyn Fn()) -> Option<File> {
    let res = open_io(path, private, answered);
    if res.is_err() {
        answered();
    }
    res.ok().flatten().map(|(dir, _)| dir)
}

fn child(
    parent: &File,
    parent_dev: u64,
    name: &OsStr,
    create: bool,
    answered: &dyn Fn(),
) -> Option<File> {
    let path = fd_path(parent).join(name);
    if create {
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => answered(),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => answered(),
            Err(_) => {
                answered();
                return None;
            }
        }
    }
    let (dir, dev) = open_io(&path, true, answered).ok().flatten()?;
    (dev == parent_dev).then_some(dir)
}

// Surfaces transport errors opening the mount root itself and reports each answered setup step so silence, not cumulative latency, bounds setup.
pub(super) fn at_checked_reporting(
    top: &Path,
    create: bool,
    answered: &dyn Fn(),
) -> std::io::Result<Vec<Location>> {
    let Some((volume, top_dev)) = open_io(top, false, answered)? else {
        return Ok(Vec::new());
    };
    let uid = crate::backend::manifestdir::current_uid();
    let build = |root: PathBuf, dir: File| {
        Some(Location {
            top: top.to_path_buf(),
            root,
            dev: top_dev,
            volume: volume.try_clone().ok()?,
            files: child(&dir, top_dev, OsStr::new("files"), create, answered)?,
            info: child(&dir, top_dev, OsStr::new("info"), create, answered)?,
        })
    };
    let mut out = Vec::new();
    if let Some(admin) = open(&fd_path(&volume).join(".Trash"), false, answered) {
        let admin_ok = admin
            .metadata()
            .is_ok_and(|meta| meta.mode() & STICKY_BIT != 0 && top_dev == meta.dev());
        answered();
        if admin_ok
            && let Some(shared) = child(&admin, top_dev, OsStr::new(&uid.to_string()), create, answered)
            && let Some(loc) = build(top.join(".Trash").join(uid.to_string()), shared)
        {
            out.push(loc);
            // A valid sticky .Trash/<uid> handles active moves without creating an unused .Trash-<uid>.
            if create {
                return Ok(out);
            }
        }
    }
    let name = format!(".Trash-{uid}");
    if let Some(own) = child(&volume, top_dev, OsStr::new(&name), create, answered)
        && let Some(loc) = build(top.join(name), own)
    {
        out.push(loc);
    }
    Ok(out)
}

// Read-only discovery never creates a Trash; moves try the administrator's directory first.
pub(super) fn at(top: &Path, create: bool) -> Vec<Location> {
    at_checked_reporting(top, create, &|| {}).unwrap_or_default()
}

// Only mounts a move could have used are opened, so a stalled network mount or an automount point is never touched.
pub(super) fn known() -> Vec<Location> {
    let mut tops = std::collections::BTreeSet::new();
    for (mount, _, served) in mountinfo::mount_roots_in(&mount_body()) {
        if served {
            tops.insert(mount);
        }
    }
    tops.into_iter().flat_map(|top| at(&top, false)).collect()
}
