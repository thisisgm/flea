// What a move copied: one keyed hash per entry, so a source goes only while every entry in it is still the one the copy read.
use super::deep;
use crate::backend::copyread::{FUSE_MAGIC, NFS_MAGIC};
use crate::backend::iomount::mountinfo;
use crate::backend::statx::fresh::Share;
use crate::backend::undo::ItemIdentity;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{File, Metadata};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// The file-type bits of st_mode.
const S_IFMT: u32 = 0o170000;

// Eight bytes an entry, so a tree of a million files costs a few megabytes until its source is gone; a hard-linked file also keeps its name.
#[derive(Default)]
pub(crate) struct Stamps {
    keys: RandomState,
    seen: HashSet<u64>,
    // The first name met of each file with several, by device and inode, and its stamp without the ctime.
    linked: HashMap<(u64, u64), (u64, PathBuf)>,
    // The names this move holds of a file it holds under two or more: each one's stamp without the ctime, and the first one's, which names the file.
    loose: HashMap<u64, u64>,
    // By that first stamp, the names not yet removed, and how the last removal left the file.
    names: RefCell<HashMap<u64, BTreeSet<PathBuf>>>,
    left: RefCell<HashMap<u64, Left>>,
    pub(super) share: Share,
    pub(super) undo: bool,
    // The item the copy opened, and the newest change to anything below it.
    pub(crate) root: Option<ItemIdentity>,
    newest: (i64, i64),
    // A look at an entry on a share failed or found another item, so nobody knows whose the copy's folder is by now.
    pub(crate) unsure: Cell<bool>,
}

// A file's ctime and count of names right after this move took one name away: any later edit moves the ctime again.
type Left = ((i64, i64), u64);

fn left(meta: &Metadata) -> Left {
    ((meta.ctime(), meta.ctime_nsec()), meta.nlink())
}

thread_local! {
    // The stamps of the move this thread is copying; a plain copy keeps none.
    static OPEN: RefCell<Option<Stamps>> = const { RefCell::new(None) };
}

pub(crate) fn begin() {
    OPEN.with(|open| *open.borrow_mut() = Some(Stamps::default()));
}

// The share the entries are on, so the look each one goes by asks its server.
pub(crate) fn on(undo: bool, share: impl FnOnce() -> Share) {
    OPEN.with_borrow_mut(|open| {
        if let Some(stamps) = open.as_mut().filter(|stamps| stamps.share == Share::Other) {
            (stamps.share, stamps.undo) = (share(), undo);
        }
    });
}

// The same for what a copy reads. Its magic comes first, so a local disk costs no look at the mounts.
pub(super) fn reads(magic: Option<i64>, dev: u64) {
    if matches!(magic, Some(NFS_MAGIC | FUSE_MAGIC)) {
        on(false, || Share::on(dev, &mountinfo().unwrap_or_default()));
    }
}

// Each entry is noted from the metadata its own copy started from, before a byte of it is read.
pub(crate) fn note(named: &Path, meta: &Metadata) {
    OPEN.with(|open| {
        if let Some(stamps) = open.borrow_mut().as_mut() {
            if stamps.root.is_none() {
                stamps.root = Some(ItemIdentity::record(meta));
            } else {
                stamps.newest = stamps.newest.max((meta.ctime(), meta.ctime_nsec()));
            }
            stamps.seen.insert(stamps.stamp(named, meta, true));
            if meta.is_dir() || meta.nlink() < 2 {
                return;
            }
            let loose = stamps.stamp(named, meta, false);
            let file = (meta.dev(), meta.ino());
            let (first, name) = stamps
                .linked
                .entry(file)
                .or_insert_with(|| (loose, named.to_path_buf()));
            if *first != loose {
                stamps.loose.extend([(*first, *first), (loose, *first)]);
                let names = stamps.names.get_mut().entry(*first).or_default();
                names.extend([name.clone(), named.to_path_buf()]);
            }
        }
    });
}

// The folder the copy reads from, which can be another one than the look before its open saw.
pub(super) fn opened(folder: &File) {
    OPEN.with_borrow_mut(|open| {
        if let Some(stamps) = open {
            stamps.root = folder.metadata().ok().map(|meta| ItemIdentity::record(&meta));
        }
    });
}

pub(crate) fn take() -> Option<Stamps> {
    OPEN.with(|open| open.borrow_mut().take())
}

impl Stamps {
    // Whether nothing below the folder changed after the folder itself did, which a copy sets last.
    pub(crate) fn newest_root(&self) -> bool {
        self.root.as_ref().is_some_and(|root| self.newest <= root.to_parts().5)
    }

    // No inode: vfat and FUSE hand out a new one once an entry leaves the cache. A folder's own times move with its entries, which are judged one by one.
    fn stamp(&self, named: &Path, meta: &Metadata, changed: bool) -> u64 {
        let shape = (!meta.is_dir()).then(|| (meta.len(), (meta.mtime(), meta.mtime_nsec())));
        let changed = shape
            .filter(|_| changed)
            .map(|_| (meta.ctime(), meta.ctime_nsec()));
        self.keys.hash_one((
            named.as_os_str().as_bytes(),
            meta.mode() & S_IFMT,
            (self.undo && self.share == Share::Other).then(|| (meta.dev(), meta.ino())),
            shape,
            changed,
        ))
    }

    // Asked of each entry right before it goes. Only a file this move took another name from may show a newer ctime, and only the one that removal left.
    pub(crate) fn holds(&self, named: &Path, meta: &Metadata) -> bool {
        let file = || self.loose.get(&self.stamp(named, meta, false));
        self.seen.contains(&self.stamp(named, meta, true))
            || file().is_some_and(|file| self.left.borrow().get(file) == Some(&left(meta)))
    }

    // Told of each entry right after it went, with what it was right before. Its file is read through a name that remains: a descriptor
    // held across the removal would make NFS keep the name. Anything but one name fewer leaves no note, so the other names stay.
    pub(crate) fn gone(&self, named: &Path, was: &Metadata) {
        if was.nlink() < 2 {
            return;
        }
        let Some(file) = self.loose.get(&self.stamp(named, was, false)) else {
            return;
        };
        let mut names = self.names.borrow_mut();
        let Some(names) = names.get_mut(file) else {
            return;
        };
        names.remove(named);
        let Some((name, now)) = names
            .first()
            .and_then(|name| Some((name, deep::look_at(name).ok()?)))
        else {
            return;
        };
        let same = (now.dev(), now.ino()) == (was.dev(), was.ino())
            && self.loose.get(&self.stamp(name, &now, false)) == Some(file);
        if same && now.nlink() + 1 == was.nlink() {
            self.left.borrow_mut().insert(*file, left(&now));
        }
    }

    // Refuses a source holding anything the copy never read, or read in an earlier state.
    pub(crate) fn unchanged(&self, src: &Path, cancel: &AtomicBool) -> io::Result<()> {
        deep::walk(src, &mut |named, _, meta| {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::Error::other("cancelled"));
            }
            if self.seen.contains(&self.stamp(named, meta, true)) {
                Ok(())
            } else {
                Err(deep::changed_since())
            }
        })
    }
}

#[cfg(test)]
#[path = "movestamp_tests.rs"]
mod tests;
