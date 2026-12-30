// Per-filesystem batch_syncfs confirmation and test seams for durability tracking.
#[cfg(test)]
use std::cell::{Cell, RefCell};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
#[cfg(test)]
use std::os::unix::io::AsRawFd;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

#[cfg(test)]
thread_local! {
    static FAIL_DIR_ID: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
    static FAKE_DEV_PREFIX: RefCell<Vec<(PathBuf, u64)>> = const { RefCell::new(Vec::new()) };
    static FAIL_SYNCFS_DEV: Cell<Option<(u64, i32)>> = const { Cell::new(None) };
    static PEAK_TRACK: RefCell<Option<(PathBuf, usize)>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn test_set_fail_dir_id(id: Option<(u64, u64)>) {
    FAIL_DIR_ID.with(|v| v.set(id));
}

#[cfg(test)]
pub(crate) fn test_set_fake_dev_prefixes(prefixes: Vec<(PathBuf, u64)>) {
    FAKE_DEV_PREFIX.with(|v| *v.borrow_mut() = prefixes);
}

#[cfg(test)]
pub(crate) fn test_set_fail_syncfs_dev(fail: Option<(u64, i32)>) {
    FAIL_SYNCFS_DEV.with(|v| v.set(fail));
}

#[cfg(test)]
pub(crate) fn test_track_peak_under(root: Option<PathBuf>) {
    PEAK_TRACK.with(|slot| *slot.borrow_mut() = root.map(|r| (r, 0)));
}

#[cfg(test)]
pub(crate) fn test_take_peak_open() -> usize {
    PEAK_TRACK.with(|slot| slot.borrow_mut().take().map_or(0, |(_, peak)| peak))
}

#[cfg(test)]
pub(crate) fn note_peak_open() {
    PEAK_TRACK.with(|slot| {
        if let Some((root, peak)) = slot.borrow_mut().as_mut() {
            let open = super::test_open_under(root);
            if open > *peak {
                *peak = open;
            }
        }
    });
}

#[cfg(not(test))]
#[inline]
pub(crate) fn note_peak_open() {}

#[cfg(test)]
pub(super) fn reset_test_seams() {
    FAIL_DIR_ID.with(|v| v.set(None));
    FAKE_DEV_PREFIX.with(|v| v.borrow_mut().clear());
    FAIL_SYNCFS_DEV.with(|v| v.set(None));
    PEAK_TRACK.with(|v| *v.borrow_mut() = None);
}

#[cfg(test)]
pub(super) fn reset_test_counts() {
    FAIL_DIR_ID.with(|v| v.set(None));
    FAIL_SYNCFS_DEV.with(|v| v.set(None));
}

pub(super) fn dir_id_fails(file: &File) -> bool {
    #[cfg(test)]
    {
        FAIL_DIR_ID
            .with(|v| v.get())
            .is_some_and(|id| file.metadata().is_ok_and(|m| (m.dev(), m.ino()) == id))
    }
    #[cfg(not(test))]
    {
        let _ = file;
        false
    }
}

pub(super) fn held_file_dev(file: &File) -> io::Result<u64> {
    #[cfg(test)]
    {
        let matched = FAKE_DEV_PREFIX.with(|v| {
            let prefixes = v.borrow();
            if prefixes.is_empty() {
                return None;
            }
            let link = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
            prefixes
                .iter()
                .filter(|(prefix, _)| link.starts_with(prefix))
                .max_by_key(|(prefix, _)| prefix.as_os_str().len())
                .map(|(_, dev)| *dev)
        });
        if let Some(dev) = matched {
            return Ok(dev);
        }
    }
    file.metadata().map(|m| m.dev())
}

#[cfg(test)]
pub(super) fn syncfs_dev_errno(dev: Option<u64>) -> i32 {
    if let Some(actual) = dev
        && let Some((target, errno)) = FAIL_SYNCFS_DEV.with(|v| v.get())
        && actual == target
    {
        return errno;
    }
    0
}

// `/proc/self/fd/<n>` is a kernel magic symlink to an already-pinned directory, so open with O_DIRECTORY only.
pub(super) fn open_pinned_fd(path: &Path) -> io::Result<File> {
    note_peak_open();
    let file = OpenOptions::new().read(true).custom_flags(crate::oflags::O_DIRECTORY).open(path)?;
    note_peak_open();
    Ok(file)
}

pub(super) fn fsync_dir_open(file: &File) -> io::Result<()> {
    if dir_id_fails(file) {
        return Err(io::Error::other("simulated dir fsync failure"));
    }
    #[cfg(test)]
    super::test_log("dir");
    file.sync_all()
}

pub(crate) fn fsync_dir_file(file: &File) -> io::Result<()> {
    if super::seam_flush(true) {
        return Err(io::Error::other("simulated fsync failure"));
    }
    fsync_dir_open(file)
}

pub(super) fn sync_deferred_path(key: (u64, u64), path: &Path) -> io::Result<()> {
    let file = match crate::backend::opsreq::destdir::resolve_held_dir(path)
        .map_err(crate::backend::opsreq::destdir::WalkError::into_io)?
    {
        crate::backend::opsreq::destdir::HeldTarget::Pinned { dir, .. } => dir,
        crate::backend::opsreq::destdir::HeldTarget::Direct(p) => crate::backend::copyfile::deep::open_long(p)?,
    };
    let meta = file.metadata()?;
    if (meta.dev(), meta.ino()) != key {
        return Err(io::Error::other("pinned directory changed"));
    }
    fsync_dir_file(&file)
}

// Confirms once per distinct destination filesystem in `held` while every original stays open.
pub(super) fn syncfs_held_files(
    held: &[File],
    fail_clone: bool,
    mut sync_one: impl FnMut(&File, Option<u64>) -> io::Result<()>,
) -> io::Result<()> {
    let mut seen_devs: Vec<u64> = Vec::new();
    let mut first_err: Option<io::Error> = None;
    for file in held {
        let dev = match held_file_dev(file) {
            Ok(d) => {
                if seen_devs.contains(&d) {
                    continue;
                }
                seen_devs.push(d);
                Some(d)
            }
            Err(_) => None,
        };
        if fail_clone {
            first_err.get_or_insert_with(|| io::Error::other("unconfirmed batch"));
            break;
        }
        let clone = match file.try_clone() {
            Ok(c) => c,
            Err(_) => {
                first_err.get_or_insert_with(|| io::Error::other("unconfirmed batch"));
                break;
            }
        };
        #[cfg(test)]
        super::test_log("clone");
        let result = sync_one(&clone, dev);
        drop(clone);
        #[cfg(test)]
        super::test_log("clone-drop");
        if let Err(e) = result {
            first_err.get_or_insert(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
