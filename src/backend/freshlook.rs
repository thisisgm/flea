// The look a delete goes by, answered by the server: a client's cache can show an item another computer replaced since.
use crate::backend::archivework::unguessable;
#[cfg(not(test))]
use std::fs::{hard_link, remove_file, symlink_metadata};
use std::os::unix::fs::MetadataExt;
#[cfg(not(test))]
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::{fmt, fs::Metadata, io};
#[cfg(test)]
use fake::{hard_link, remove_file, symlink, symlink_metadata};

pub(crate) const TAKEN: &str = "another item took its name";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Share {
    #[default]
    Other,
    Nfs,
    Sshfs,
}

impl Share {
    pub(crate) fn on(dev: u64, mounts: &str) -> Share {
        match crate::backend::mountinfo::fstype_for_dev(dev, mounts).as_deref() {
            Some("nfs" | "nfs4") => Share::Nfs,
            Some("fuse.sshfs") => Share::Sshfs,
            _ => Share::Other,
        }
    }

    // The item and its inode number. On any error it stays, "not found" too. rmdir takes only an empty folder, so no question is spent on one.
    pub(crate) fn look(self, at: &Path, folder: bool) -> io::Result<(Metadata, u64)> {
        if folder || self == Share::Other {
            return plain(at);
        }
        if self == Share::Sshfs {
            return ask_sshfs(at);
        }
        let _ = plain(at);
        ask_nfs(at)
    }
}

fn plain(at: &Path) -> io::Result<(Metadata, u64)> {
    symlink_metadata(at).map(|meta| (meta.clone(), meta.ino()))
}

// A forced stat follows the old file's handle and misses one moved aside. link(2) asks for the name, and "/" never gets another one.
// It must not be the first call on a name this client just made: Linux leaves a mark in it unset, and by chance the first
// one takes the name for a delegated one, asks nobody and sets the mark.
pub(crate) fn ask_nfs(at: &Path) -> io::Result<(Metadata, u64)> {
    #[cfg(test)]
    fake::asked(at);
    match hard_link("/", at) {
        Err(e) if !matches!(e.raw_os_error(), Some(libc::EEXIST | libc::EXDEV | libc::EPERM)) => Err(e),
        _ => plain(at),
    }
}

// sshfs answers a stat, even a forced one, from its own cache for 20 seconds, and an open renews that cache only while nobody
// writes to the mount. A second name is in no cache, and its link is made to what the server has at the first one. The
// inode number is made up here for each name, so it stays the one of the first.
fn ask_sshfs(at: &Path) -> io::Result<(Metadata, u64)> {
    #[cfg(test)]
    fake::asked(at);
    let (first, ino) = plain(at)?;
    let link = first.is_symlink();
    let second = asked_name(at);
    let missing = || symlink_metadata(&second).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    match hard_link(at, &second).map_err(no_links) {
        Ok(()) => {
            let there = symlink_metadata(&second);
            take_away(second)?;
            Ok((there?, ino))
        }
        // Linux itself refuses a second name of another owner's symlink, and such a server finds nothing behind a broken one.
        Err(e) if link && (e.kind() == io::ErrorKind::Unsupported || e.kind() == io::ErrorKind::NotFound && missing()) => read_again(at, first, ino),
        // A refusal comes for each file of another owner, so it costs one stat and no listing. This computer refuses a link of
        // another owner itself, so where the server does it, such a link is new or the server looked at what the link leads to.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && missing() => match link {
            false => Err(e),
            true if follows_links(at)? => read_again(at, first, ino),
            true => Err(io::Error::other(TAKEN)),
        },
        Err(e) if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::AlreadyExists) || !listed(&second)? => Err(e),
        // The name was made and still an error came: it is of another kind than the first one, or a broken link that sshfs
        // hides with -o follow_symlinks. A macOS or FreeBSD server gives it to what a symlink leads to. sshfs forgets what it
        // knew of the first name once the second one is made, so the link is read from the server.
        Err(_) => {
            take_away(second)?;
            if link { read_again(at, first, ino) } else { Err(io::Error::other(TAKEN)) }
        }
    }
}

fn asked_name(beside: &Path) -> PathBuf {
    beside.with_file_name(format!(".flea-asked-{:x}", unguessable()))
}

// Whether the server refuses a second name even for a link to a folder that is made here: then it looks at the folder.
// An error of its own, never the refusal, comes when that cannot be asked or a name stays, so the item is kept.
fn follows_links(at: &Path) -> io::Result<bool> {
    let (own, second) = (asked_name(at), asked_name(at));
    let made = symlink(".", &own).map_err(io::Error::other);
    let answer = made.and_then(|()| hard_link(&own, &second).map_err(no_links));
    let stays = |name: &PathBuf| remove_file(name).is_err_and(|e| e.kind() != io::ErrorKind::NotFound);
    let mut left: Vec<PathBuf> = [second, own].into_iter().filter(stays).collect();
    if let Some(name) = left.pop() {
        return Err(io::Error::other(Left(name)));
    }
    match answer {
        Ok(()) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(true),
        Err(e) => Err(io::Error::other(e)),
    }
}

// A readlink fails once the server has a file there. Where no second name was made, sshfs answers it from its cache for 20
// seconds after another program here has read the link.
fn read_again(at: &Path, first: Metadata, ino: u64) -> io::Result<(Metadata, u64)> {
    match std::fs::read_link(at) {
        Ok(target) if target.as_os_str().len() as u64 == first.len() => Ok((first, ino)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(e),
        _ => Err(io::Error::other(TAKEN)),
    }
}

// Only for a name that ask_sshfs made itself.
fn take_away(second: PathBuf) -> io::Result<()> {
    remove_file(&second).map_err(|_| io::Error::other(Left(second)))
}

// Whether its folder shows this name, also when a stat of it answers "not found".
fn listed(at: &Path) -> io::Result<bool> {
    for entry in std::fs::read_dir(at.parent().unwrap_or(Path::new("/")))? {
        if Some(&*entry?.file_name()) == at.file_name() {
            return Ok(true);
        }
    }
    Ok(false)
}

// The second name that a look could not take away again.
#[derive(Debug)]
struct Left(PathBuf);
impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.0.file_name().unwrap_or_default();
        write!(f, "a second name of this file was left beside it: {}", name.display())
    }
}
impl std::error::Error for Left {}

// The path to show for a look that failed: the name it left behind, if any.
pub(crate) fn left_by(e: &io::Error) -> Option<PathBuf> {
    e.get_ref()?.downcast_ref::<Left>().map(|left| left.0.clone())
}

// A mount that makes no hard links cannot answer: Undo keeps the item there, and a move looks as before.
fn no_links(e: io::Error) -> io::Error {
    match e.raw_os_error() {
        Some(libc::ENOSYS | libc::EOPNOTSUPP | libc::EPERM) => io::Error::new(
            io::ErrorKind::Unsupported,
            "this mount cannot tell what the server has at this name now, so undo left it in place",
        ),
        _ => e,
    }
}

#[cfg(test)]
#[path = "freshlook_fake.rs"]
pub(crate) mod fake;
