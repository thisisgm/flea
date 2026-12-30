// The folders held open now, so a path below a descriptor still reads as the name its asker knows.
use std::borrow::Cow;
#[cfg(test)]
use std::cell::Cell;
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

#[cfg(test)]
thread_local! {
    static LOOKUPS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_take_lookups() -> usize {
    LOOKUPS.with(|count| count.replace(0))
}

fn note_lookup() {
    #[cfg(test)]
    LOOKUPS.with(|count| count.set(count.get() + 1));
}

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

fn parse_fd_digits(bytes: &[u8]) -> Option<RawFd> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

// True when path is "/proc/self/fd/<fd>/<single_normal_leaf>" with no parent folders or dot segments.
pub(super) fn is_single_fd_leaf(path: &Path) -> bool {
    let Some(rest) = path.as_os_str().as_bytes().strip_prefix(FD_ROOT) else {
        return false;
    };
    let Some(slash) = rest.iter().position(|&b| b == b'/') else {
        return false;
    };
    let leaf = &rest[slash + 1..];
    !leaf.is_empty()
        && leaf != b"."
        && leaf != b".."
        && !leaf.contains(&b'/')
        && parse_fd_digits(&rest[..slash]).is_some()
}

// True when path is "/proc/self/fd/<fd>" (with at most one trailing "/") and no child components.
pub(super) fn is_bare_fd_root(path: &Path) -> bool {
    let Some(rest) = path.as_os_str().as_bytes().strip_prefix(FD_ROOT) else {
        return false;
    };
    let fd_bytes = rest.strip_suffix(b"/").unwrap_or(rest);
    !fd_bytes.contains(&b'/') && parse_fd_digits(fd_bytes).is_some()
}

// Parses "/proc/self/fd/<fd>/<rest>" without locking HELD, allocating, or normalizing trailing dot segments.
pub(super) fn parse_fd(path: &Path) -> Option<(RawFd, &Path)> {
    let rest = path.as_os_str().as_bytes().strip_prefix(FD_ROOT)?;
    let (fd_bytes, mut tail) = match rest.iter().position(|&b| b == b'/') {
        Some(slash) => (&rest[..slash], &rest[slash + 1..]),
        None => (rest, &[][..]),
    };
    while let Some(next) = tail.strip_prefix(b"/") {
        tail = next;
    }
    let fd = parse_fd_digits(fd_bytes)?;
    Some((fd, Path::new(std::ffi::OsStr::from_bytes(tail))))
}

fn lookup_proved(fd: RawFd) -> Option<bool> {
    let held = held();
    held.iter().find(|folder| folder.fd == fd).map(|folder| folder.proved)
}

// Sample input: "/proc/self/fd/9/a/b" gives (9, "a/b") while 9 is a held folder, without allocating.
pub(super) fn split_fd_borrowed(path: &Path) -> Option<(RawFd, &Path)> {
    let (fd, rest) = parse_fd(path)?;
    note_lookup();
    lookup_proved(fd)?;
    Some((fd, rest))
}

// Whether a path reaches its item through a held folder, which no child process and no later reader can follow.
pub(crate) fn is_held(path: &Path) -> bool {
    parse_fd(path).and_then(|(fd, _)| lookup_proved(fd)).is_some()
}

// Whether the held folder is a proof's own, which nobody asked for by its identity.
pub(crate) fn is_proved(path: &Path) -> bool {
    parse_fd(path).and_then(|(fd, _)| lookup_proved(fd)).unwrap_or(false)
}

// The name a held path was shown under, for a rule that reads mounts or records by name; any other path is itself.
pub(crate) fn spelled(path: &Path) -> Cow<'_, Path> {
    let Some((fd, rest)) = parse_fd(path) else {
        return Cow::Borrowed(path);
    };
    let held = held();
    let Some(folder) = held.iter().find(|folder| folder.fd == fd) else {
        return Cow::Borrowed(path);
    };
    if rest.as_os_str().is_empty() {
        Cow::Owned(folder.shown.clone())
    } else {
        Cow::Owned(folder.shown.join(rest))
    }
}
