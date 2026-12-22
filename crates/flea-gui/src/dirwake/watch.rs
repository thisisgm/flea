use super::{DirWatch, Watches, IN_DELETE_SELF};
use std::{
    ffi::{c_char, c_int, CString, OsStr},
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
};

// SAFETY: The declarations match the Linux libc inotify ABI.
unsafe extern "C" {
    fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(fd: c_int, wd: c_int) -> c_int;
}

const IN_ATTRIB: u32 = 0x4;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_MOVE_SELF: u32 = 0x800;
const IN_MASK_ADD: u32 = 1 << 29;
const IN_ONLYDIR: u32 = 1 << 24;
const IN_DONT_FOLLOW: u32 = 1 << 25;
// Ancestors only need component changes, so sibling writes and metadata touches never wake poll.
const ANCESTOR_MASK: u32 = IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF
    | IN_ONLYDIR
    | IN_DONT_FOLLOW;
// Wait for IN_CLOSE_WRITE rather than IN_MODIFY so non-atomic O_TRUNC + write never wakes on a 0-byte file.
const DIR_MASK: u32 = ANCESTOR_MASK | IN_ATTRIB | IN_CLOSE_WRITE;
const FILE_MASK: u32 = IN_ATTRIB | IN_CLOSE_WRITE | IN_DELETE_SELF | IN_MOVE_SELF | IN_DONT_FOLLOW;
// Linux resolves at most 40 symbolic links in a path lookup.
const MAX_SYMLINK_HOPS: usize = 40;
// Bound the number of ancestor watches in one directory lookup, including expanded links.
const MAX_PATH_COMPONENTS: usize = 256;

struct WatchPath<'a> {
    inotify: c_int,
    placed: &'a mut Watches,
    components_left: usize,
    links_left: usize,
}

fn at_path(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn place(
    inotify: c_int,
    placed: &mut Watches,
    path: &Path,
    mask: u32,
    filter: Option<&OsStr>,
) -> io::Result<()> {
    let raw =
        CString::new(path.as_os_str().as_bytes()).map_err(|error| at_path(path, error.into()))?;
    // SAFETY: inotify stays open during the call and raw is a live NUL-terminated path.
    let wd = unsafe { inotify_add_watch(inotify, raw.as_ptr(), mask | IN_MASK_ADD) };
    if wd < 0 {
        return Err(at_path(path, io::Error::last_os_error()));
    }
    let filters = placed.entry(wd).or_default();
    if !filters.iter().any(|existing| existing.as_deref() == filter) {
        filters.push(filter.map(ToOwned::to_owned));
    }
    Ok(())
}

impl WatchPath<'_> {
    // A missing component is already covered by its parent, so the next wake can continue the walk.
    fn resolve(&mut self, path: &Path, at: &mut PathBuf) -> io::Result<bool> {
        for component in path.components() {
            self.components_left = self.components_left.checked_sub(1).ok_or_else(|| {
                at_path(
                    path,
                    io::Error::new(io::ErrorKind::InvalidInput, "watch path is too deep"),
                )
            })?;
            match component {
                Component::RootDir => *at = PathBuf::from(component.as_os_str()),
                Component::ParentDir => {
                    at.pop();
                }
                Component::Normal(name) if !self.descend(at, name)? => return Ok(false),
                _ => {}
            }
        }
        Ok(true)
    }

    fn descend(&mut self, at: &mut PathBuf, name: &OsStr) -> io::Result<bool> {
        // Arm the parent first so replacements during lookup queue another wake.
        place(self.inotify, self.placed, at, ANCESTOR_MASK, Some(name))?;
        at.push(name);
        let meta = match fs::symlink_metadata(&*at) {
            Ok(meta) => meta,
            Err(error) if missing_component(&error) => return Ok(false),
            Err(error) => return Err(at_path(at, error)),
        };
        if !meta.file_type().is_symlink() {
            return Ok(meta.is_dir());
        }
        self.links_left = self.links_left.checked_sub(1).ok_or_else(|| {
            at_path(
                at,
                io::Error::new(io::ErrorKind::InvalidInput, "too many directory symlinks"),
            )
        })?;
        let target = fs::read_link(&*at).map_err(|error| at_path(at, error))?;
        at.pop();
        self.resolve(&target, at)
    }
}

fn arm_dir(inotify: c_int, spec: &DirWatch, placed: &mut Watches) -> io::Result<()> {
    let path = if spec.dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        &spec.dir
    };
    let mut watch = WatchPath {
        inotify,
        placed,
        components_left: MAX_PATH_COMPONENTS,
        links_left: MAX_SYMLINK_HOPS,
    };
    let mut at = PathBuf::new();
    let absolute = std::path::absolute(path).map_err(|error| at_path(path, error))?;
    if watch.resolve(&absolute, &mut at)? {
        match place(inotify, placed, &at, DIR_MASK, spec.filter.as_deref()) {
            Err(error) if missing_component(&error) => {}
            result => result?,
        }
    }
    Ok(())
}

fn missing_component(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

fn arm_input(inotify: c_int, spec: &DirWatch, placed: &mut Watches) -> io::Result<()> {
    arm_dir(inotify, spec, placed)?;
    let Some(file) = &spec.filter else {
        return Ok(());
    };
    let mut path = spec.dir.join(file);
    for hop in 0..=MAX_SYMLINK_HOPS {
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if missing_component(&error) => return Ok(()),
            Err(error) => return Err(at_path(&path, error)),
        };
        if meta.is_file() {
            // The inode reports writes through hard links outside the watched directories.
            return match place(inotify, placed, &path, FILE_MASK, None) {
                // The parent remains armed while a refused inode watch waits for re-arm.
                Err(error) if missing_component(&error) => Ok(()),
                result => result,
            };
        }
        if !meta.file_type().is_symlink() || hop == MAX_SYMLINK_HOPS {
            break;
        }
        let target = match fs::read_link(&path) {
            Ok(target) => target,
            Err(error) if missing_component(&error) => return Ok(()),
            Err(error) => return Err(at_path(&path, error)),
        };
        path.set_file_name(target);
        if let Some(target) = DirWatch::file(&path) {
            arm_dir(inotify, &target, placed)?;
        }
    }
    Ok(())
}

pub(super) fn arm(
    inotify: c_int,
    name: &str,
    dirs: &[DirWatch],
    told: &mut [bool],
    held: &mut Watches,
) -> bool {
    let mut all = true;
    let mut placed = Watches::new();
    for (spec, told) in dirs.iter().zip(told) {
        if let Err(error) = arm_input(inotify, spec, &mut placed) {
            all = false;
            if !std::mem::replace(told, true) {
                eprintln!("flea-gui: {name} wake: watch {error}; its changes wait for the poll");
            }
        }
    }
    for wd in held.keys().filter(|watch| !placed.contains_key(watch)) {
        // SAFETY: inotify stays open and wd is a watch descriptor previously returned for it.
        unsafe { inotify_rm_watch(inotify, *wd) };
    }
    *held = placed;
    all
}
