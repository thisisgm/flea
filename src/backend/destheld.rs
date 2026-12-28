// The folders held open now, so a path below a descriptor still reads as the name its asker knows.
use std::borrow::Cow;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const FD_ROOT: &[u8] = b"/proc/self/fd/";

struct Folder {
    fd: RawFd,
    shown: PathBuf,
    proved: bool,
}

static HELD: Mutex<Vec<Folder>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<Folder>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn note(fd: RawFd, shown: &Path) {
    held().push(Folder { fd, shown: shown.to_path_buf(), proved: false });
}

pub(super) fn prove(fd: RawFd) {
    held().iter_mut().filter(|folder| folder.fd == fd).for_each(|folder| folder.proved = true);
}

pub(super) fn forget(fd: RawFd) {
    held().retain(|folder| folder.fd != fd);
}

pub(crate) fn open_folders() -> usize {
    held().len()
}

// Sample input: "/proc/self/fd/9/a/b" while 9 holds the folder shown as "/d/A" gives that folder, "a/b" and whether a proof holds it.
fn split(path: &Path) -> Option<(PathBuf, PathBuf, bool)> {
    let rest = path.as_os_str().as_bytes().strip_prefix(FD_ROOT)?;
    let mut parts = Path::new(std::ffi::OsStr::from_bytes(rest)).components();
    let fd: RawFd = parts.next()?.as_os_str().to_str()?.parse().ok()?;
    let held = held();
    let folder = held.iter().find(|folder| folder.fd == fd)?;
    Some((folder.shown.clone(), parts.as_path().to_path_buf(), folder.proved))
}

// Whether a path reaches its item through a held folder, which no child process and no later reader can follow.
pub(crate) fn is_held(path: &Path) -> bool {
    split(path).is_some()
}

// Whether the held folder is a proof's own, which nobody asked for by its identity.
pub(crate) fn is_proved(path: &Path) -> bool {
    split(path).is_some_and(|(_, _, proved)| proved)
}

// Sample input: "/proc/self/fd/9/a/b" gives "a/b" while 9 is a held folder.
pub(crate) fn below_held(path: &Path) -> Option<PathBuf> {
    split(path).map(|(_, rest, _)| rest)
}

// The name a held path was shown under, for a rule that reads mounts or records by name; any other path is itself.
pub(crate) fn spelled(path: &Path) -> Cow<'_, Path> {
    match split(path) {
        Some((shown, rest, _)) if rest.as_os_str().is_empty() => Cow::Owned(shown),
        Some((shown, rest, _)) => Cow::Owned(shown.join(rest)),
        None => Cow::Borrowed(path),
    }
}
