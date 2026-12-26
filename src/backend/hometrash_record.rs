use super::{deletion_date_local, percent_encode, spelled};
use std::ffi::{OsStr, OsString};
use std::os::unix::{ffi::OsStrExt as _, fs::OpenOptionsExt as _};
use std::path::{Path, PathBuf};

// Suffixes 2 up to one below this are tried; past them every Trash name counts as taken, so the reserve gives up instead of looping for good.
const SUFFIX_LIMIT: usize = 1000;
// Linux NAME_MAX minus ".trashinfo", so the info record beside every Trash entry fits on disk.
const TRASH_NAME_MAX: usize = 255 - ".trashinfo".len();
// Candidate Trash name for attempt n (1 = plain, 2.. = stem.N.ext), shortened on a UTF-8 boundary when needed.
fn candidate_name(file_name: &OsStr, n: usize, max: usize) -> Option<OsString> {
    if n == 1 && file_name.len() <= TRASH_NAME_MAX {
        return Some(file_name.to_os_string());
    }
    let suffix = if n == 1 { String::new() } else { format!(".{n}") };
    crate::backend::ops::bounded_name(file_name, &suffix, max)
}

pub(crate) fn random_number() -> usize {
    std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0) as usize >> 1
}

// Reserves the first free Trash name: its info file created exclusively and written, synced when asked, and no files entry of that name.
pub(crate) fn reserve(
    files: Option<&Path>,
    info: &Path,
    original: &Path,
    name: &OsStr,
    first: usize,
    sync: bool,
    answered: &dyn Fn(),
) -> std::io::Result<(OsString, PathBuf)> {
    let max = if first == 1 { TRASH_NAME_MAX } else { 143 - ".trashinfo".len() };
    for candidate in (first..first + SUFFIX_LIMIT).filter_map(|n| candidate_name(name, n, max)) {
        let info_path = info.join(info_name(&candidate));
        let opened = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&info_path);
        answered();
        let mut info_file = match opened {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        // A files entry this call did not create is another item's, so its name is taken too.
        let taken = files.is_some_and(|files| {
            let taken = files.join(&candidate).symlink_metadata().is_ok();
            answered();
            taken
        });
        if taken {
            let _ = std::fs::remove_file(&info_path);
            answered();
            continue;
        }
        let body = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(spelled(original).as_os_str().as_bytes()),
            deletion_date_local()
        );
        let written = std::io::Write::write_all(&mut info_file, body.as_bytes());
        answered();
        if let Err(e) = written.and_then(|()| {
            if sync {
                sync_record(&info_file)
            } else {
                Ok(())
            }
        }) {
            let _ = std::fs::remove_file(&info_path);
            return Err(e);
        }
        return Ok((candidate, info_path));
    }
    Err(std::io::Error::other("every Trash name is taken"))
}

#[cfg(test)]
thread_local! {
    static RECORD_SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FAIL_RECORD_SYNC: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

// Test seam: the next record sync on this thread answers this errno, as a full server does.
#[cfg(test)]
pub(crate) fn test_fail_record_sync(code: i32) {
    FAIL_RECORD_SYNC.with(|v| v.set(Some(code)));
}

// Test seam: how many info files were synced one by one since the last read.
#[cfg(test)]
pub(crate) fn test_take_record_syncs() -> usize {
    RECORD_SYNCS.with(|v| v.replace(0))
}

// Confirms one info file's bytes on the drive before its item moves.
fn sync_record(file: &std::fs::File) -> std::io::Result<()> {
    #[cfg(test)]
    RECORD_SYNCS.with(|v| v.set(v.get() + 1));
    #[cfg(test)]
    if let Some(code) = FAIL_RECORD_SYNC.with(|v| v.take()) {
        return Err(std::io::Error::from_raw_os_error(code));
    }
    file.sync_all()
}

// A Trash file name's record name, raw bytes kept.
pub(crate) fn info_name(name: &OsStr) -> OsString {
    let mut out = name.to_os_string();
    out.push(".trashinfo");
    out
}
