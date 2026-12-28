//! Opens a picture a document names, only when the file it reaches is under the document's own folder.
use flea::backend::regfile::{self, RegularFile};
use std::path::Path;
#[cfg(unix)]
use std::os::fd::AsRawFd;

/// The regular file at `path`, its links followed, when it really lives under `folder` and is no larger than `limit`.
pub(super) fn open(path: &Path, folder: &Path, limit: u64) -> Option<RegularFile> {
    let folder = folder.canonicalize().ok()?;
    let real = path
        .canonicalize()
        .ok()
        .filter(|at| at.starts_with(&folder))?;
    let file = regfile::open_if_regular(&real, flea::oflags::O_NOFOLLOW).ok()?;
    #[cfg(unix)]
    {
        // A folder swapped for a link since the check opened another file, and the descriptor names the one it holds.
        let held = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
        (held.starts_with(&folder) && file.metadata().ok()?.len() <= limit).then_some(file)
    }
    #[cfg(not(unix))]
    {
        (file.metadata().ok()?.len() <= limit).then_some(file)
    }
}

#[cfg(test)]
#[path = "contained_tests.rs"]
mod tests;
