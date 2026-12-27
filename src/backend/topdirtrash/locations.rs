// Opens and validates per-mount topdir Trash roots (.Trash/$uid and .Trash-$uid) by pinned directory file descriptors.
use super::mount_body;
use crate::backend::mountinfo;
use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const STICKY_BIT: u32 = 0o1000;
const PATH_DIR_FLAGS: i32 =
    crate::oflags::O_PATH | crate::oflags::O_NOFOLLOW | crate::oflags::O_DIRECTORY;
const READ_DIR_FLAGS: i32 = crate::oflags::O_NOFOLLOW | crate::oflags::O_DIRECTORY;

pub(super) struct Location {
    pub top: PathBuf,
    pub root: PathBuf,
    pub dev: u64,
    pub volume: File,
    pub files: File,
    pub info: File,
}

// Opened O_PATH handles for one restore URI whose metadata checks can overlap with reading the record.
pub(super) struct PendingLocation {
    pub top: PathBuf,
    pub root: PathBuf,
    pub volume: File,
    pub admin: Option<File>,
    pub root_dir: File,
    pub files: File,
    pub info: File,
}

pub(super) fn fd_path(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

fn open_dir_flags(path: &Path, flags: i32) -> std::io::Result<File> {
    OpenOptions::new().read(true).custom_flags(flags).open(path)
}

pub(super) fn open_dir_nofollow(path: &Path) -> std::io::Result<(File, u64)> {
    let dir = open_dir_flags(path, PATH_DIR_FLAGS)?;
    let meta = dir.metadata()?;
    Ok((dir, meta.dev()))
}

pub(super) fn open_dir_read_nofollow(path: &Path) -> std::io::Result<(File, u64)> {
    let dir = match open_dir_flags(path, READ_DIR_FLAGS) {
        // A drop folder may be written and entered but not read, and a restore needs no more than that.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return open_dir_nofollow(path)
        }
        opened => opened?,
    };
    let meta = dir.metadata()?;
    Ok((dir, meta.dev()))
}

fn is_private_owned(meta: &Metadata) -> bool {
    meta.uid() == crate::backend::manifestdir::current_uid() && meta.mode() & 0o077 == 0
}

fn open_io(
    path: &Path,
    private: bool,
    answered: &(dyn Fn() + Sync),
) -> std::io::Result<Option<(File, u64)>> {
    let dir = open_dir_flags(path, PATH_DIR_FLAGS)?;
    answered();
    let meta = dir.metadata()?;
    answered();
    let allowed = !private || is_private_owned(&meta);
    Ok(allowed.then_some((dir, meta.dev())))
}

fn open(path: &Path, private: bool, answered: &(dyn Fn() + Sync)) -> Option<File> {
    let res = open_io(path, private, answered);
    if res.is_err() {
        answered();
    }
    res.ok().flatten().map(|(dir, _)| dir)
}

pub(super) fn child(
    parent: &File,
    parent_dev: u64,
    name: &OsStr,
    create: bool,
    answered: &(dyn Fn() + Sync),
) -> Option<File> {
    let path = fd_path(parent).join(name);
    // Try opening first so an already-present Trash pays no uncached mkdir RPCs on network mounts.
    match open_io(&path, true, answered) {
        Ok(Some((dir, dev))) => return (dev == parent_dev).then_some(dir),
        Ok(None) => return None,
        Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => answered(),
        Err(_) => {
            answered();
            return None;
        }
    }
    let made = std::fs::DirBuilder::new().mode(0o700).create(&path);
    answered();
    if made
        .as_ref()
        .is_err_and(|error| error.kind() != std::io::ErrorKind::AlreadyExists)
    {
        return None;
    }
    let opened = open_io(&path, true, answered).ok().flatten();
    let ours = opened.and_then(|(dir, dev)| (dev == parent_dev).then_some(dir));
    // A server that gives the new folder to another user makes it useless here, so it goes again, as gio removes its own.
    if ours.is_none() && made.is_ok() {
        let _ = std::fs::remove_dir(&path);
        answered();
    }
    ours
}

fn build_location<const REMOTE: bool>(
    top: &Path,
    volume: &File,
    top_dev: u64,
    root: PathBuf,
    dir: &File,
    create: bool,
    answered: &(dyn Fn() + Sync),
) -> Option<Location> {
    let open = |name| child(dir, top_dev, OsStr::new(name), create, answered);
    let (files, info) = if REMOTE {
        let (files, info) = std::thread::scope(|scope| {
            let info = scope.spawn(|| open("info"));
            (open("files"), info.join().ok().flatten())
        });
        (files?, info?)
    } else {
        (open("files")?, open("info")?)
    };
    Some(Location {
        top: top.to_path_buf(),
        root,
        dev: top_dev,
        volume: volume.try_clone().ok()?,
        files,
        info,
    })
}

impl PendingLocation {
    // Runs all required ownership, mode, sticky-bit and st_dev checks in parallel before any mutation.
    pub(super) fn verify(&self, answered: &(dyn Fn() + Sync)) -> std::io::Result<Option<u64>> {
        let stat = |dir: &File| {
            let meta = dir.metadata();
            answered();
            meta
        };
        let joined = |task: std::thread::ScopedJoinHandle<'_, std::io::Result<Metadata>>| {
            task.join()
                .unwrap_or_else(|_| Err(std::io::Error::other("join")))
        };
        let (vol_m, adm_m, private) = std::thread::scope(|scope| {
            let private =
                [&self.root_dir, &self.files, &self.info].map(|dir| scope.spawn(move || stat(dir)));
            let admin = self
                .admin
                .as_ref()
                .map(|dir| scope.spawn(move || stat(dir)));
            (stat(&self.volume), admin.map(joined), private.map(joined))
        });
        let top_dev = vol_m?.dev();
        if let Some(adm) = adm_m {
            let adm = adm?;
            if adm.mode() & STICKY_BIT == 0 || adm.dev() != top_dev {
                return Ok(None);
            }
        }
        for meta in private {
            let meta = meta?;
            if !is_private_owned(&meta) || meta.dev() != top_dev {
                return Ok(None);
            }
        }
        Ok(Some(top_dev))
    }
}

// One folder below a held one; None when it does not exist.
fn open_named(
    parent: &File,
    name: &str,
    answered: &(dyn Fn() + Sync),
) -> std::io::Result<Option<File>> {
    let path = fd_path(parent).join(name);
    #[cfg(test)]
    if let Some(error) = forced_open_error(parent, name) {
        return Err(error);
    }
    let opened = open_dir_flags(&path, PATH_DIR_FLAGS);
    answered();
    match opened {
        Ok(dir) => Ok(Some(dir)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

// Paths whose opens, or whose restore's last step, answer an errno; shared, since both run on worker threads, and keyed by each test's own sandbox.
#[cfg(test)]
static FAIL_AT: std::sync::Mutex<Vec<(PathBuf, i32)>> = std::sync::Mutex::new(Vec::new());
#[cfg(test)]
pub(super) fn test_fail_at(path: &Path, errno: Option<i32>) {
    let mut fails = FAIL_AT.lock().unwrap_or_else(|e| e.into_inner());
    fails.retain(|(at, _)| at != path);
    fails.extend(errno.map(|code| (path.to_path_buf(), code)));
}
#[cfg(test)]
fn forced_open_error(parent: &File, name: &str) -> Option<std::io::Error> {
    forced_error(&std::fs::read_link(fd_path(parent)).ok()?.join(name))
}
#[cfg(test)]
pub(super) fn forced_error(path: &Path) -> Option<std::io::Error> {
    let fails = FAIL_AT.lock().unwrap_or_else(|e| e.into_inner());
    let code = fails.iter().find(|(at, _)| at == path)?.1;
    Some(std::io::Error::from_raw_os_error(code))
}

// Opens only the O_PATH directory handles for the exact Trash root named by a restore URI.
pub(super) fn open_uri_handles(
    top: &Path,
    uri_path: &Path,
    answered: &(dyn Fn() + Sync),
) -> std::io::Result<Option<PendingLocation>> {
    let uid = crate::backend::manifestdir::current_uid();
    let uid_str = uid.to_string();
    let admin_root = top.join(".Trash").join(&uid_str);
    let own_name = format!(".Trash-{uid}");
    let own_root = top.join(&own_name);
    let parent = uri_path.parent();
    let is_admin = parent == Some(admin_root.join("files").as_path());
    let is_own = !is_admin && parent == Some(own_root.join("files").as_path());
    if !is_admin && !is_own {
        return Ok(None);
    }
    let volume = open_dir_flags(top, PATH_DIR_FLAGS)?;
    answered();
    let (admin, root, root_dir) = if is_admin {
        let Some(admin) = open_named(&volume, ".Trash", answered)? else {
            return Ok(None);
        };
        let Some(shared) = open_named(&admin, &uid_str, answered)? else {
            return Ok(None);
        };
        (Some(admin), admin_root, shared)
    } else {
        let Some(own) = open_named(&volume, &own_name, answered)? else {
            return Ok(None);
        };
        (None, own_root, own)
    };
    let (files, info) = std::thread::scope(|scope| {
        let info_task = scope.spawn(|| open_named(&root_dir, "info", answered));
        let files = open_named(&root_dir, "files", answered);
        (
            files,
            info_task
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("join"))),
        )
    });
    let (Some(files), Some(info)) = (files?, info?) else {
        return Ok(None);
    };
    Ok(Some(PendingLocation {
        top: top.to_path_buf(),
        root,
        volume,
        admin,
        root_dir,
        files,
        info,
    }))
}

// The checked location of the Trash root one restore URI names; None when it is gone or not private to this user.
pub(super) fn open_for_uri(
    top: &Path,
    uri_path: &Path,
    answered: &(dyn Fn() + Sync),
) -> std::io::Result<Option<Location>> {
    let Some(p) = open_uri_handles(top, uri_path, answered)? else {
        return Ok(None);
    };
    let Some(dev) = p.verify(answered)? else {
        return Ok(None);
    };
    Ok(Some(Location {
        top: p.top,
        root: p.root,
        dev,
        volume: p.volume,
        files: p.files,
        info: p.info,
    }))
}

// Surfaces transport errors opening the mount root itself and reports each answered setup step so silence, not cumulative latency, bounds setup.
// skip_dev names a device left alone, so nothing is made on it.
pub(super) fn at_checked_reporting<const REMOTE: bool>(
    top: &Path,
    create: bool,
    skip_dev: Option<u64>,
    answered: &(dyn Fn() + Sync),
) -> std::io::Result<Vec<Location>> {
    let Some((volume, top_dev)) = open_io(top, false, answered)? else {
        return Ok(Vec::new());
    };
    if skip_dev == Some(top_dev) {
        return Ok(Vec::new());
    }
    let uid = crate::backend::manifestdir::current_uid();
    let mut out = Vec::new();
    if let Some(admin) = open(&fd_path(&volume).join(".Trash"), false, answered) {
        let admin_ok = admin
            .metadata()
            .is_ok_and(|meta| meta.mode() & STICKY_BIT != 0 && top_dev == meta.dev());
        answered();
        if admin_ok
            && let Some(shared) = child(
                &admin,
                top_dev,
                OsStr::new(&uid.to_string()),
                create,
                answered,
            )
            && let Some(loc) = build_location::<REMOTE>(
                top,
                &volume,
                top_dev,
                top.join(".Trash").join(uid.to_string()),
                &shared,
                create,
                answered,
            )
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
        && let Some(loc) = build_location::<REMOTE>(
            top,
            &volume,
            top_dev,
            top.join(name),
            &own,
            create,
            answered,
        )
    {
        out.push(loc);
    }
    Ok(out)
}

// Read-only discovery never creates a Trash; moves try the administrator's directory first.
pub(super) fn at(top: &Path, create: bool) -> Vec<Location> {
    at_checked_reporting::<false>(top, create, None, &|| {}).unwrap_or_default()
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
