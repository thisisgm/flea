// The look a delete goes by, answered by the server: a client's cache can show an item another computer replaced since.
use crate::backend::archivework::unguessable;
use crate::error::FleaError;
#[cfg(not(test))]
use std::fs::{hard_link, read_dir, remove_file, symlink_metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fmt, fs::Metadata, io};
#[cfg(test)]
use fake::{hard_link, read_dir, remove_file, symlink_metadata};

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
        self.look_by(at, folder, || second_name(at))
    }

    // For a caller that may stop waiting: `second` hands out the second name before anything is asked, so the caller can know it.
    pub(crate) fn look_by(self, at: &Path, folder: bool, second: impl FnOnce() -> PathBuf) -> io::Result<(Metadata, u64)> {
        if folder || self == Share::Other {
            return plain(at);
        }
        if self == Share::Sshfs {
            return ask_sshfs(at, second());
        }
        let _ = plain(at);
        ask_nfs(at)
    }

    // An NFS client remembers for seconds who has a name, and that a name is free. Opening the folder asks the server once
    // whether anything in it changed, so the next stat of every name there is a fresh one. A folder that cannot be read stays as it was.
    pub(crate) fn ask_folder(self, at: &Path) {
        if self == Share::Nfs {
            #[cfg(test)]
            fake::asked(at);
            drop(read_dir(at));
        }
    }
}

pub(crate) fn second_name(at: &Path) -> PathBuf {
    at.with_file_name(format!(".flea-asked-{:x}", unguessable()))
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
fn ask_sshfs(at: &Path, second: PathBuf) -> io::Result<(Metadata, u64)> {
    #[cfg(test)]
    fake::asked(at);
    let (first, ino) = plain(at)?;
    let link = first.is_symlink();
    match hard_link(at, &second).map_err(no_links) {
        Ok(()) => {
            let there = symlink_metadata(&second);
            take_away(second)?;
            Ok((there?, ino))
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        // Linux, here and on the server, refuses a second name of another owner's symlink. A server that gives it to what a
        // symlink leads to finds nothing behind a broken one and refuses one of a folder.
        Err(e) if never_made(&second, link, &e) => match e.kind() {
            io::ErrorKind::Unsupported | io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied if link => read_again(at, first, ino),
            _ => Err(e),
        },
        // The name was made and still an error came: it is of another kind than the first one, or a broken link that sshfs
        // hides with -o follow_symlinks. A macOS or FreeBSD server gives it to what a symlink leads to. sshfs forgets what it
        // knew of the first name once the second one is made, so the link is read from the server.
        Err(_) => {
            take_away(second)?;
            if link { read_again(at, first, ino) } else { Err(io::Error::other(TAKEN)) }
        }
    }
}

// Only an answer of the server counts, so a name in doubt is taken away or named. A stat asks it, but answers "not found"
// for a broken link under -o follow_symlinks, which never shows a link as one. sshfs then said "not found" to the hard link
// too, and it forgot the list of the folder when it made the name. After a lost answer that list can be an old one, and the
// server may still make the name.
fn never_made(second: &Path, link: bool, refused: &io::Error) -> bool {
    symlink_metadata(second).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        && match refused.kind() {
            io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => true,
            io::ErrorKind::NotFound => link || listed(second).is_ok_and(|there| !there),
            _ => false,
        }
}

// A readlink fails once the server has a file there, so only another link passes, as it does without this look. Its length
// tells nothing: -o transform_symlinks answers another target than the server has. Where no second name was made, sshfs
// answers from its cache for 20 seconds after somebody here has read the link. The copy of a move has just done that, so a
// move sees nothing newer there, as without this look. It serves Undo.
fn read_again(at: &Path, first: Metadata, ino: u64) -> io::Result<(Metadata, u64)> {
    match std::fs::read_link(at) {
        Ok(_) => Ok((first, ino)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(e),
        Err(_) => Err(io::Error::other(TAKEN)),
    }
}

// Only for a name that ask_sshfs made itself.
fn take_away(second: PathBuf) -> io::Result<()> {
    remove_file(&second).map_err(|_| io::Error::other(Left(second)))
}

fn listed(at: &Path) -> io::Result<bool> {
    for entry in read_dir(at.parent().unwrap_or(Path::new("/")))? {
        if Some(&*entry?.file_name()) == at.file_name() {
            return Ok(true);
        }
    }
    Ok(false)
}

// The second name that a look could not take away again, or could not find out about.
#[derive(Debug)]
struct Left(PathBuf);
impl fmt::Display for Left {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.0.file_name().unwrap_or_default();
        write!(f, "a second name of this file may be left beside it: {}", name.display())
    }
}
impl std::error::Error for Left {}

// For a caller that stopped waiting: nobody hears any more whether the look took its second name away.
pub(crate) fn unheard(second: &Path, mut stopped: FleaError) -> FleaError {
    stopped.msg = format!("{}, and {}", stopped.msg.trim_end_matches('.'), Left(second.to_path_buf()));
    stopped
}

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
