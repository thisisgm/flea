// What a move copied: one keyed hash per entry, so a source goes only while every entry in it is still the one the copy read.
use super::deep;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs::Metadata;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// The file-type bits of st_mode.
const S_IFMT: u32 = 0o170000;

// Eight bytes an entry, so a tree of a million files costs a few megabytes until its source is gone.
#[derive(Default)]
pub(crate) struct Stamps {
    keys: RandomState,
    seen: HashSet<u64>,
    // The first name met of each file with several, by device and inode: its stamp without the ctime.
    linked: HashMap<(u64, u64), u64>,
    // The files this move holds under two names or more, without their ctime, and how many names each had when copied.
    loose: HashMap<u64, u64>,
}

thread_local! {
    // The stamps of the move this thread is copying; a plain copy keeps none.
    static OPEN: RefCell<Option<Stamps>> = const { RefCell::new(None) };
}

pub(crate) fn begin() {
    OPEN.with(|open| *open.borrow_mut() = Some(Stamps::default()));
}

// Each entry is noted from the metadata its own copy started from, before a byte of it is read.
pub(crate) fn note(named: &Path, meta: &Metadata) {
    OPEN.with(|open| {
        if let Some(stamps) = open.borrow_mut().as_mut() {
            stamps.seen.insert(stamps.stamp(named, meta, true));
            if meta.is_dir() || meta.nlink() < 2 {
                return;
            }
            let loose = stamps.stamp(named, meta, false);
            let file = (meta.dev(), meta.ino());
            let first = *stamps.linked.entry(file).or_insert(loose);
            if first != loose {
                stamps.loose.insert(first, meta.nlink());
                stamps.loose.insert(loose, meta.nlink());
            }
        }
    });
}

pub(crate) fn take() -> Option<Stamps> {
    OPEN.with(|open| open.borrow_mut().take())
}

impl Stamps {
    // No inode: vfat and FUSE hand out a new one once an entry leaves the cache. A folder's own times move with its entries, which are judged one by one.
    fn stamp(&self, named: &Path, meta: &Metadata, changed: bool) -> u64 {
        let shape = (!meta.is_dir()).then(|| (meta.len(), (meta.mtime(), meta.mtime_nsec())));
        let changed = shape
            .filter(|_| changed)
            .map(|_| (meta.ctime(), meta.ctime_nsec()));
        self.keys.hash_one((
            named.as_os_str().as_bytes(),
            meta.mode() & S_IFMT,
            shape,
            changed,
        ))
    }

    // Asked of each entry right before it goes. Only a file that lost another of its names since the copy may show a newer ctime.
    pub(crate) fn holds(&self, named: &Path, meta: &Metadata) -> bool {
        let names = || self.loose.get(&self.stamp(named, meta, false));
        self.seen.contains(&self.stamp(named, meta, true))
            || names().is_some_and(|names| meta.nlink() < *names)
    }

    // Refuses a source holding anything the copy never read, or read in an earlier state.
    pub(crate) fn unchanged(&self, src: &Path) -> io::Result<()> {
        deep::walk(src, &mut |named, _, meta| {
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
