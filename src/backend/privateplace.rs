// Where a private folder stands when the folder it serves is one others can write to: on the same mount, inside a
// folder only this user can write to, so its name is this user's alone and the emptied folder can go.
use super::owner_only;
use crate::backend::copyfile::{held_path, open_dir};
use std::fs::{DirBuilder, File, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;

// A folder of this user's own, and the names below it that lead to Flea's.
type Root = (PathBuf, &'static [&'static str]);

// How a variable is read: production reads the process environment, a test names its own values.
type Get<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

fn roots_from(get: Get) -> Vec<Root> {
    let named: [(&str, &'static [&'static str]); 3] = [
        ("XDG_RUNTIME_DIR", &["flea-stage"]),
        ("XDG_CACHE_HOME", &["flea", "stage"]),
        ("HOME", &[".cache", "flea", "stage"]),
    ];
    let found = named
        .into_iter()
        .filter_map(|(name, below)| Some((get(name)?, below)));
    found.filter(|(base, _)| base.is_absolute()).collect()
}

fn roots() -> Vec<Root> {
    // A test that did not ask for them never writes in the home of whoever runs it.
    #[cfg(test)]
    if !super::faults::OWN_ROOTS.get() {
        return Vec::new();
    }
    roots_from(&crate::userfile::env_dir)
}

// The mount an open folder is on. A rename stays on one, and two mounts of one drive share a device number.
// Sample input: /proc/self/fdinfo/7 holds `pos: 0`, `flags: 0104000`, `mnt_id: 57`, one per line.
#[derive(Clone, Copy, PartialEq)]
struct Mount {
    dev: u64,
    id: u64,
}

fn mount_of(folder: &File) -> Option<Mount> {
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", folder.as_raw_fd())).ok()?;
    let id = info.lines().find_map(|line| line.strip_prefix("mnt_id:"))?;
    Some(Mount {
        dev: folder.metadata().ok()?.dev(),
        id: id.trim().parse().ok()?,
    })
}

// Whether a name this user makes in here stays theirs: nobody else can write to the folder, or it is sticky and its owner
// is root or this user, as /tmp and /dev/shm are.
pub(crate) fn keeps_names(folder: &Metadata) -> bool {
    const STICKY: u32 = 0o1000;
    let trusted = |uid| uid == crate::runid::caller_uid() || uid == 0 || uid == UNMAPPED && root_is_unmapped();
    owner_only(folder) || folder.mode() & STICKY != 0 && trusted(folder.uid())
}

// The number a user namespace shows for every owner it does not map, root among them.
const UNMAPPED: u32 = 65534;

// Sample input: "0 0 4294967295" maps every user, and "1000 1000 1" maps one user and not root.
fn root_is_unmapped() -> bool {
    std::fs::read_to_string("/proc/self/uid_map")
        .is_ok_and(|map| !map.lines().any(|line| line.split_whitespace().next() == Some("0")))
}

// Whether someone else could swap an item in this folder between a look at it and its unlink. A FUSE, SMB, FAT, exFAT or
// NTFS mount shows modes of its own making, so nothing can be read from them there.
pub(crate) fn others_can_swap(folder: &std::path::Path) -> bool {
    const FAT: [i64; 4] = [0x4D44, 0x2011_BAB0, 0x7366_746E, 0x5346_544E];
    let made_up = || {
        crate::backend::fsinfo::magic_of(folder).is_some_and(|magic| {
            FAT.contains(&magic) || crate::backend::copymanifest::own_times(magic)
        })
    };
    !folder.metadata().is_ok_and(|meta| keeps_names(&meta)) && !made_up()
}

fn is_own(folder: &File, mount: Mount) -> bool {
    mount_of(folder) == Some(mount) && folder.metadata().is_ok_and(|meta| owner_only(&meta))
}

// Every folder on the way is opened without following a link and is this user's alone before the next is made in it.
fn reach((base, below): Root, mount: Mount) -> Option<File> {
    let mut at = open_dir(&base).ok()?;
    for name in below {
        if !is_own(&at, mount) {
            return None;
        }
        let next = held_path(&at).join(name);
        match DirBuilder::new().mode(super::OWNER_ONLY).create(&next) {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return None,
            _ => at = open_dir(&next).ok()?,
        }
    }
    is_own(&at, mount).then_some(at)
}

// The folder this one is in, while that is on the same mount.
fn above(at: &File, mount: Mount) -> Option<File> {
    let up = open_dir(&held_path(at).join("..")).ok()?;
    // The top folder is its own parent.
    let ino = |folder: &File| folder.metadata().map(|meta| meta.ino()).ok();
    (mount_of(&up) == Some(mount) && ino(&up) != ino(at)).then_some(up)
}

// The folders a private one for `beside` may stand in, best first: Flea's own, then the nearest above it that is
// this user's alone. A drive with none of these gives nothing.
pub(super) fn outside(beside: &File) -> impl Iterator<Item = File> {
    let mount = mount_of(beside);
    let own = roots()
        .into_iter()
        .filter_map(move |root| reach(root, mount?));
    let first = mount.and_then(|mount| above(beside, mount));
    let up = std::iter::successors(first, move |at| above(at, mount?));
    own.chain(up.filter(move |at| mount.is_some_and(|mount| is_own(at, mount))))
}

// The nearest folder above that keeps this user's names though others write there. Only an item passing through may
// stand in one, because the folder made for it goes again.
fn sticky(beside: &File) -> Option<File> {
    let mount = mount_of(beside)?;
    std::iter::successors(above(beside, mount), |at| above(at, mount))
        .find(|at| at.metadata().is_ok_and(|meta| keeps_names(&meta)))
}

impl super::PrivateDir {
    // A removal may stage only where the directory can be reclaimed safely.
    pub(crate) fn reclaimable(beside: &std::path::Path, leaf: &std::ffi::OsStr) -> std::io::Result<Self> {
        let beside = super::hold_folder(beside)?;
        if super::gvfs_modes_are_real(&super::shown(&beside)) == Some(false) {
            return Err(ErrorKind::Unsupported.into());
        }
        if keeps_names(&beside.metadata()?) {
            return Self::make_in(beside, None, leaf, true);
        }
        for outside in outside(&beside).chain(sticky(&beside)) {
            if let Ok(made) = Self::make_in(beside.try_clone()?, Some(outside), leaf, true) {
                return Ok(made);
            }
        }
        Err(ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
#[path = "privateplace_tests.rs"]
mod tests;
