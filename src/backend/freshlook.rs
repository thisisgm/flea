// The look a delete goes by, answered by the server: a client's cache can show an item another computer replaced since.
use std::fs::{hard_link, remove_file, Metadata};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{io, path::Path};

// Two moves off one folder ask at the same time, and a cut can leave a name behind.
static ASKED: AtomicU64 = AtomicU64::new(0);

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

    // The item and its inode number. On an error it stays. rmdir takes only an empty folder, so no question is spent on one.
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
    at.symlink_metadata().map(|meta| (meta.clone(), meta.ino()))
}

// The hook of a test knows an item by its plain name, also where a walk holds its folder by descriptor.
#[cfg(test)]
fn asked(at: &Path) {
    let folder = at.parent().unwrap().canonicalize().unwrap();
    let name = folder.join(at.file_name().unwrap()).with_extension("asked");
    crate::backend::opsreq::destdir::test_hook::passed(&name);
}

// A forced stat follows the old file's handle and misses one moved aside. link(2) asks for the name, and "/" never gets another one.
// It must not be the first call on a name this client just made: Linux leaves a mark in it unset, and by chance the first
// one takes the name for a delegated one, asks nobody and sets the mark.
pub(crate) fn ask_nfs(at: &Path) -> io::Result<(Metadata, u64)> {
    #[cfg(test)]
    asked(at);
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
    asked(at);
    let (first, ino) = plain(at)?;
    let (pid, seq) = (std::process::id(), ASKED.fetch_add(1, Ordering::Relaxed));
    let second = at.with_file_name(format!(".flea-asked-{pid}-{seq}"));
    let there = link(at, &second).map_err(no_links).and_then(|()| second.symlink_metadata());
    // sshfs can make the name and still answer an error, so it is taken away in either case.
    let gone = remove_file(&second);
    // In a test a local folder stands for the share, and there a second name moves the ctime, which sshfs never shows.
    let there = if cfg!(test) { there.and(Ok(first)) } else { there };
    there.and_then(|meta| gone.map(|()| (meta, ino)))
}

#[cfg(not(test))]
use std::fs::hard_link as link;
#[cfg(test)]
fn link(at: &Path, second: &Path) -> io::Result<()> {
    let folder = at.parent().unwrap().canonicalize().unwrap();
    match NO_LINKS.lock().unwrap().as_ref().is_some_and(|mount| folder.starts_with(mount)) {
        true => Err(io::Error::from_raw_os_error(libc::EPERM)),
        false => hard_link(at, second),
    }
}
#[cfg(test)]
static NO_LINKS: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
// Below this folder no second name can be made, on any thread.
#[cfg(test)]
pub(crate) fn test_no_links(mount: Option<&Path>) {
    *NO_LINKS.lock().unwrap() = mount.map(Path::to_path_buf);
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
