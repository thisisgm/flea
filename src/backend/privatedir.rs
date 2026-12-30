// A folder of this process's own inside one others can write to, where an item is checked with nobody able to swap it.
use super::ItemIdentity;
use crate::backend::copyfile::{held_path, open_dir};
use crate::backend::gvfsroot::gvfs_modes_are_real;
use crate::backend::mountinfo::mount_type_in;
use crate::backend::renamecompat::{
    hard_link, rename_exclusive, EINVAL, ENOSYS, EOPNOTSUPP, EPERM,
};
use crate::error::io_message;
use crate::oflags::{O_DIRECTORY, O_PATH};
use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "inherited.rs"]
mod inherited;
#[path = "privateplace.rs"]
pub(crate) mod place;

static NEXT: AtomicUsize = AtomicUsize::new(0);
// How many names an earlier crash may already hold before the folder gives up.
const NAME_TRIES: usize = 1000;
const OWNER_ONLY: u32 = 0o700;
// The write bits that would let another user change what the folder holds.
const OTHERS_WRITE: u32 = 0o022;
const EXDEV: i32 = 18;
const NOT_PRIVATE: &str = "this drive cannot keep a folder private";
// What the kernel ends an open folder's path with once that name is gone.
const DELETED: &[u8] = b" (deleted)";

// An errno that says the mount has no such call answers Unsupported; every other one stays the error it is.
fn lacks(error: io::Error, codes: &[i32]) -> io::Error {
    match error.raw_os_error() {
        Some(code) if codes.contains(&code) => ErrorKind::Unsupported.into(),
        _ => error,
    }
}

// The atomic rename and nothing else: a mount without it answers Unsupported and moves nothing.
pub(crate) fn exclusive(from: &Path, to: &Path) -> io::Result<()> {
    rename_exclusive(from, to).map_err(|e| lacks(e, &[EINVAL, EOPNOTSUPP, ENOSYS]))
}

// Holds the folder a path leads to, through a link if it is one. A folder this user may write to and not read is held
// without read access: every step below it goes by the descriptor's path, which needs none.
pub(crate) fn hold_folder(path: &Path) -> io::Result<File> {
    let open = |flags| {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(flags).open(path)
    };
    match open(O_DIRECTORY) {
        Err(e) if e.kind() == ErrorKind::PermissionDenied => open(O_DIRECTORY | O_PATH),
        opened => opened,
    }
}

// This user's folder, and closed to every other writer.
pub(crate) fn owner_only(folder: &Metadata) -> bool {
    folder.uid() == crate::runid::caller_uid() && folder.mode() & OTHERS_WRITE == 0
}

// Where an open folder is, through any link that led to it, for a rule that reads mounts by name.
fn shown(folder: &File) -> PathBuf {
    std::fs::read_link(held_path(folder)).unwrap_or_default()
}

fn next_name() -> String {
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(".flea-private-{}-{next}", std::process::id())
}

fn same(one: &Metadata, other: &Metadata) -> bool {
    ItemIdentity::record(one).same_item(&ItemIdentity::record(other))
}

// The opened folder is empty and no one else's to write to, or nothing goes into it.
fn verify(dir: &File) -> io::Result<()> {
    if owner_only(&dir.metadata()?) && std::fs::read_dir(held_path(dir))?.next().is_none() {
        return Ok(());
    }
    Err(io::Error::new(ErrorKind::Unsupported, NOT_PRIVATE))
}

// Where an item that had to stay is: the path that led to it just now, or None when no path was confirmed to.
#[derive(Debug)]
pub(crate) struct Kept(pub(crate) Option<PathBuf>);

impl std::fmt::Display for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(path) => write!(f, "kept as {}", path.display()),
            None => f.write_str("kept in a private folder whose location could not be confirmed"),
        }
    }
}

pub(crate) struct PrivateDir {
    // The folder the item is made for or taken from.
    beside: File,
    // The folder this one stands in, when others can write to that one and a safer one is on the same mount.
    outside: Option<File>,
    // The private folder, or `beside` itself where the item stands bare.
    dir: File,
    // That folder's name, or the bare item's own.
    name: String,
    leaf: PathBuf,
    bare: bool,
}

impl PrivateDir {
    // For an item made here, which gets the group and access list one made in `beside` would. `leaf` is its name.
    pub(crate) fn within(beside: &Path, leaf: &OsStr) -> io::Result<PrivateDir> {
        Self::open(beside, leaf, true)
    }

    // For an item that is already there and only passes through.
    pub(crate) fn claiming(beside: &Path, leaf: &OsStr) -> io::Result<PrivateDir> {
        Self::open(beside, leaf, false)
    }

    pub(crate) fn set_leaf(&mut self, leaf: &OsStr) {
        self.leaf.clear();
        self.leaf.push(leaf);
    }

    pub(crate) fn recovery_paths(&self) -> io::Result<(PathBuf, PathBuf)> {
        let source = shown(&self.beside);
        let stage = shown(&self.dir);
        if !source.is_absolute() || !stage.is_absolute() || !self.is_at(&stage) {
            return Err(ErrorKind::NotFound.into());
        }
        Ok((source.join(&self.leaf), stage.join(&self.leaf)))
    }

    // In a folder others can write to the emptied one would have to stay, and would keep that folder from being
    // removed, so it stands outside when it can.
    fn open(beside: &Path, leaf: &OsStr, makes: bool) -> io::Result<PrivateDir> {
        // A held folder is spelled as a /proc link, so this one open follows it; every later step goes by descriptor.
        let beside = hold_folder(beside)?;
        if gvfs_modes_are_real(&shown(&beside)) == Some(false) {
            return Self::bare(beside, leaf);
        }
        if !owner_only(&beside.metadata()?) {
            for outside in place::outside(&beside) {
                let Ok(private) = Self::make(beside.try_clone()?, Some(outside), leaf) else {
                    continue;
                };
                if !makes || inherited::copy(&beside, &private.dir, OWNER_ONLY).is_ok() {
                    return Ok(private);
                }
            }
        }
        Self::make(beside, None, leaf)
    }

    // A desktop mount that makes its modes up (SMB, WebDAV) keeps no folder private, and an anonymous SMB session may be
    // refused inside the one it just made, so the item waits under a hidden name in the folder it is for.
    fn bare(beside: File, leaf: &OsStr) -> io::Result<PrivateDir> {
        for _ in 0..NAME_TRIES {
            let name = next_name();
            match held_path(&beside).join(&name).symlink_metadata() {
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
                Ok(_) => continue,
            }
            return Ok(PrivateDir {
                dir: beside.try_clone()?,
                beside,
                outside: None,
                name,
                leaf: PathBuf::from(leaf),
                bare: true,
            });
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    fn make(beside: File, outside: Option<File>, leaf: &OsStr) -> io::Result<PrivateDir> {
        Self::make_in(beside, outside, leaf, false)
    }

    fn make_in(beside: File, outside: Option<File>, leaf: &OsStr, reclaimable: bool) -> io::Result<PrivateDir> {
        for _ in 0..NAME_TRIES {
            let name = next_name();
            let at = held_path(outside.as_ref().unwrap_or(&beside)).join(&name);
            match std::fs::DirBuilder::new().mode(OWNER_ONLY).create(&at) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                made => made?,
            }
            #[cfg(test)]
            faults::made(&at);
            let dir = open_dir(&at)?;
            // Whatever fails this may be someone else's folder, so nothing that removes one exists before it passes.
            let verified = match verify(&dir) {
                Err(e) if !reclaimable => return Err(e),
                result => result,
            };
            let private = PrivateDir {
                beside,
                outside,
                dir,
                name,
                leaf: PathBuf::from(leaf),
                bare: false,
            };
            verified?;
            return Ok(private);
        }
        Err(ErrorKind::AlreadyExists.into())
    }

    // Whether an item cannot pass between this folder and the one it serves, though both are on one mount: a
    // project quota or an encrypted folder keeps its items apart.
    pub(crate) fn crosses(&self, error: &io::Error) -> bool {
        self.outside.is_some() && error.raw_os_error() == Some(EXDEV)
    }

    // Another one for the same item, inside the folder it serves.
    pub(crate) fn inside(&self) -> io::Result<PrivateDir> {
        Self::make(self.beside.try_clone()?, None, self.leaf.as_os_str())
    }

    // The folder this one serves, held open, and which one it is, whatever any name leads to by now.
    pub(crate) fn serves(&self) -> io::Result<(File, ItemIdentity)> {
        let folder = self.beside.try_clone()?;
        let identity = ItemIdentity::record(&folder.metadata()?);
        Ok((folder, identity))
    }

    pub(crate) fn serves_parent(&self, parent: &Path) -> io::Result<bool> {
        Ok(same(&self.beside.metadata()?, &parent.metadata()?))
    }

    fn stands_in(&self) -> &File {
        self.outside.as_ref().unwrap_or(&self.beside)
    }

    // Reached through the opened folder, whatever its own name means by now.
    pub(crate) fn item(&self) -> PathBuf {
        held_path(&self.dir).join(self.inner())
    }

    // What the item is called in there.
    fn inner(&self) -> &Path {
        if self.bare {
            Path::new(&self.name)
        } else {
            &self.leaf
        }
    }

    // The same leaf in the folder this one serves.
    pub(crate) fn beside(&self) -> PathBuf {
        held_path(&self.beside).join(&self.leaf)
    }

    // The folder's own descriptor answers where it is now, and a path is named only once it leads back to that folder.
    pub(crate) fn place(&self) -> Kept {
        let Ok(read) = std::fs::read_link(held_path(&self.dir)) else {
            return Kept(None);
        };
        let bare = read.as_os_str().as_bytes().strip_suffix(DELETED);
        let bare = bare.map(|bytes| PathBuf::from(OsStr::from_bytes(bytes)));
        let at = [Some(read), bare].into_iter().flatten();
        Kept(
            at.filter(|at| self.is_at(at))
                .map(|at| at.join(self.inner()))
                .find(|item| item.symlink_metadata().is_ok()),
        )
    }

    fn is_at(&self, at: &Path) -> bool {
        let id = |folder: Metadata| (folder.dev(), folder.ino());
        match (self.dir.metadata(), at.symlink_metadata()) {
            (Ok(held), Ok(there)) => id(held) == id(there),
            _ => false,
        }
    }

    // The identity of the item just made here. One that cannot be read stays, so its error comes with where.
    pub(crate) fn identify(
        &self,
        read: io::Result<Metadata>,
    ) -> Result<ItemIdentity, (io::Error, Kept)> {
        #[cfg(test)]
        let read = faults::take(&faults::IDENTIFY).map_or(read, Err);
        read.map(|meta| ItemIdentity::record(&meta))
            .map_err(|e| (e, self.place()))
    }

    // Gives the item its public name in one step that never replaces what holds it. Ok means it has that name, so no
    // caller tries again; the text it may carry says why a second name is still in here, and where.
    pub(crate) fn publish(&self, to: &Path) -> io::Result<Option<String>> {
        match exclusive(&self.item(), to) {
            Err(e) if e.kind() == ErrorKind::Unsupported => {}
            done => return done.map(|()| None),
        }
        // link(2) refuses a taken name in the same single step, for a mount (nfs) without the rename flag.
        hard_link(&self.item(), to).map_err(|e| lacks(e, &[EPERM, EINVAL, EOPNOTSUPP, ENOSYS]))?;
        #[cfg(test)]
        faults::linked(to);
        let removed = self.unlink_if(|there| {
            // The link just made raised the count; a drive that keeps no count is asked by name.
            let named =
                there.nlink() > 1 || self.renumbered(&ItemIdentity::record(there), to).is_some();
            #[cfg(test)]
            crate::backend::opsreq::destdir::test_hook::passed(&to.with_extension("linked"));
            named
        });
        let why = match removed {
            Ok(true) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Ok(false) => "it may be the last one".to_string(),
            Err(e) => io_message(&e),
        };
        Ok(Some(format!(
            "a second name for the item could not be removed ({why}) and was {}",
            self.place()
        )))
    }

    // The item as its new name shows it, or None when that name holds another one. sshfs keeps no link count and gives
    // each name an inode of its own, so there the link that just succeeded and the content have to tell.
    pub(crate) fn renumbered(&self, made: &ItemIdentity, to: &Path) -> Option<ItemIdentity> {
        let there = ItemIdentity::record(&to.symlink_metadata().ok()?);
        let on_sshfs = || {
            let body = crate::backend::iomount::mount_body();
            mount_type_in(&shown(&self.beside), &body).as_deref() == Some("fuse.sshfs")
        };
        (made.same_item(&there) || (made.same_content(&there) && on_sshfs())).then_some(there)
    }

    // Removes the item under its private name while `ours` accepts it, and answers whether it went. `ours` may look for
    // another name of the item, and that one can go right after, so the item is read once more and a lower count keeps it.
    // unlink(2) takes a name and no condition: a name that goes between that last read and the call is not seen, and
    // Linux has no call that closes that interval.
    pub(crate) fn unlink_if(&self, ours: impl Fn(&Metadata) -> bool) -> io::Result<bool> {
        let at = self.item();
        let judged = at.symlink_metadata()?;
        if !ours(&judged) {
            return Ok(false);
        }
        let last = at.symlink_metadata()?;
        if !same(&judged, &last) || last.nlink() < judged.nlink() {
            return Ok(false);
        }
        #[cfg(test)]
        if let Some(error) = faults::take(&faults::UNLINK) {
            return Err(error);
        }
        std::fs::remove_file(at).map(|()| true)
    }

    // Takes back an item that was never published, or answers where it stays.
    pub(crate) fn discard(&self, made: &ItemIdentity) -> Result<(), Kept> {
        self.discard_if(|there| made.same_item(there))
    }

    // The same, where being the item made is not enough to remove it.
    pub(crate) fn discard_if(&self, ours: impl Fn(&ItemIdentity) -> bool) -> Result<(), Kept> {
        let removed = self.unlink_if(|there| {
            let ours = ours(&ItemIdentity::record(there));
            #[cfg(test)]
            if let Ok(parent) = std::fs::read_link(held_path(&self.beside)) {
                crate::backend::opsreq::destdir::test_hook::passed(&parent.join(&self.leaf));
            }
            ours
        });
        match removed {
            Ok(true) => Ok(()),
            _ => Err(self.place()),
        }
    }
}

impl Drop for PrivateDir {
    // rmdir goes by name, and that name is this folder's for certain only where no one else can write. Anywhere else
    // the empty folder stays. rmdir takes only an empty folder, so one that still holds an item stays with it.
    fn drop(&mut self) {
        if self.bare {
            return;
        }
        let at = held_path(self.stands_in()).join(&self.name);
        if self.stands_in().metadata().is_ok_and(|m| place::keeps_names(&m)) && self.is_at(&at) {
            let _ = std::fs::remove_dir(&at);
        }
    }
}

#[cfg(test)]
#[path = "privatedir_faults.rs"]
pub(crate) mod faults;

#[cfg(test)]
#[path = "privatedir_tests.rs"]
mod tests;
