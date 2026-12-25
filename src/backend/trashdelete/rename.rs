// Claim renames move items into a private 0700 quarantine without link+unlink breaking held dentries or FUSE inodes.
use super::*;
#[cfg(test)]
use std::cell::Cell;

const RENAME_NOREPLACE: u32 = 1;
// A kernel without renameat2 flags answers EINVAL, an old FUSE daemon EOPNOTSUPP.
const EINVAL: i32 = 22;
const EOPNOTSUPP: i32 = 95;

unsafe extern "C" {
    fn renameat2(
        oldfd: i32,
        old: *const std::os::raw::c_char,
        newfd: i32,
        new: *const std::os::raw::c_char,
        flags: u32,
    ) -> i32;
}

#[cfg(test)]
thread_local! {
    static FORCE_RENAMEAT2: Cell<Option<i32>> = const { Cell::new(None) };
    static SIMULATED_FUSE: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
pub(super) fn simulated_fuse() -> bool {
    SIMULATED_FUSE.with(Cell::get)
}

// Moves an item back to a shared folder, preserving hard-link no-clobber fallback when RENAME_NOREPLACE is absent.
pub(super) fn rename(from: &File, old: &OsStr, to: &File, new: &OsStr) -> Result<(), String> {
    #[cfg(test)]
    directory_tests::renamed();
    rename_claim(from, old, to, new).map_err(|(_, reason)| reason)
}

pub(super) fn rename_claim(
    from: &File,
    old: &OsStr,
    to: &File,
    new: &OsStr,
) -> Result<(), (ErrorKind, String)> {
    rename_fd(from, old, to, new, true)
}

// Moves an item into Flea's own 0700 quarantine so held O_PATH dentries and FUSE inodes survive mounts without RENAME_NOREPLACE.
pub(super) fn claim_rename_raw(
    from: &File,
    old: &OsStr,
    to: &File,
    new: &OsStr,
) -> Result<(), (ErrorKind, String)> {
    rename_fd(from, old, to, new, false)
}

fn rename_fd(
    from: &File,
    old: &OsStr,
    to: &File,
    new: &OsStr,
    shared_destination: bool,
) -> Result<(), (ErrorKind, String)> {
    let old = CString::new(old.as_bytes())
        .map_err(|_| (ErrorKind::InvalidInput, "Invalid Trash filename.".into()))?;
    let new = CString::new(new.as_bytes()).map_err(|_| {
        (
            ErrorKind::InvalidInput,
            "Invalid quarantine filename.".into(),
        )
    })?;
    let error = forced_renameat2().or_else(|| {
        // SAFETY: `from` and `to` stay open and `old` and `new` stay NUL-terminated for the call.
        if unsafe {
            renameat2(
                from.as_raw_fd(),
                old.as_ptr(),
                to.as_raw_fd(),
                new.as_ptr(),
                RENAME_NOREPLACE,
            )
        } == 0
        {
            None
        } else {
            Some(std::io::Error::last_os_error())
        }
    });
    if let Some(error) = error {
        // A kernel without the flag answers EINVAL or EOPNOTSUPP, so the fallback moves it.
        return match error.raw_os_error() {
            Some(EINVAL) | Some(EOPNOTSUPP) => {
                let fallback = if shared_destination {
                    rename_by_path(from, &old, to, &new)
                } else {
                    rename_into_private(from, &old, to, &new)
                };
                fallback.map_err(|e| (e.kind(), crate::error::io_message(&e)))
            }
            _ => Err((error.kind(), crate::error::io_message(&error))),
        };
    }
    Ok(())
}

fn forced_renameat2() -> Option<std::io::Error> {
    #[cfg(test)]
    {
        FORCE_RENAMEAT2
            .with(Cell::get)
            .map(std::io::Error::from_raw_os_error)
    }
    #[cfg(not(test))]
    {
        None
    }
}

// The fd rename above names no path, so the shared fallback resolves both ends through this process's own descriptor table.
fn rename_by_path(from: &File, old: &CString, to: &File, new: &CString) -> std::io::Result<()> {
    let from_path = PathBuf::from(format!("/proc/self/fd/{}", from.as_raw_fd()))
        .join(OsStr::from_bytes(old.as_bytes()));
    let to_path = PathBuf::from(format!("/proc/self/fd/{}", to.as_raw_fd()))
        .join(OsStr::from_bytes(new.as_bytes()));
    crate::backend::renamecompat::rename_noreplace(&from_path, &to_path)
}

// Private quarantines refuse any occupied target then call flagless renameat so FUSE/sshfs keeps one inode and held dentry.
fn rename_into_private(
    from: &File,
    old: &CString,
    to: &File,
    new: &CString,
) -> std::io::Result<()> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `to` stays open and `new` stays NUL-terminated for the fstatat call.
    if unsafe {
        libc::fstatat(
            to.as_raw_fd(),
            new.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        return Err(std::io::Error::from_raw_os_error(libc::EEXIST));
    }
    let lookup = std::io::Error::last_os_error();
    if lookup.kind() != ErrorKind::NotFound {
        return Err(lookup);
    }
    // SAFETY: both descriptors stay open and both CStrings stay NUL-terminated for renameat.
    if unsafe { libc::renameat(from.as_raw_fd(), old.as_ptr(), to.as_raw_fd(), new.as_ptr()) } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
