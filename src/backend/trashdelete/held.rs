// Items reached by name in a folder already open, one call each.
use super::*;

impl Identity {
    // Every identity read from disk passes here, where a test may alias its inode.
    pub(super) fn read(self) -> Self {
        let value = self;
        #[cfg(test)]
        let value = claim_tests::alias_inode(value);
        #[cfg(test)]
        let value = directory_tests::alias_inode(value);
        value
    }
}

fn of_stat(stat: &libc::stat) -> Identity {
    Identity {
        dev: stat.st_dev,
        ino: stat.st_ino,
        size: stat.st_size as u64,
        mtime: stat.st_mtime,
        nanos: stat.st_mtime_nsec,
        mode: stat.st_mode,
    }
    .read()
}

// The identity of `name` in a held folder, never following a link: identity(fd_path(..)) without resolving /proc for each item.
pub(super) fn identity_at(directory: &File, name: &OsStr) -> std::io::Result<Identity> {
    let entry = CString::new(name.as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: directory keeps its descriptor open and entry its NUL-terminated name for the call, and stat is the struct stat fstatat fills.
    let result = if unsafe {
        libc::fstatat(
            directory.as_raw_fd(),
            entry.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        // SAFETY: fstatat returned 0, so it filled stat.
        Ok(of_stat(unsafe { stat.assume_init_ref() }))
    } else {
        Err(std::io::Error::last_os_error())
    };
    #[cfg(test)]
    let result = claim_tests::renumber_staged(&fd_path(directory, name), result);
    #[cfg(test)]
    let result = directory_tests::renumber_staged(&fd_path(directory, name), result);
    result
}
// Removes `name` from a held folder; a folder must be empty, and a link goes rather than what it names.
pub(super) fn remove_at(directory: &File, name: &OsStr, folder: bool) -> std::io::Result<()> {
    let entry = CString::new(name.as_bytes())?;
    let flags = if folder { libc::AT_REMOVEDIR } else { 0 };
    // SAFETY: directory keeps its descriptor open and entry its NUL-terminated name for the call; unlinkat keeps neither.
    if unsafe { libc::unlinkat(directory.as_raw_fd(), entry.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
