// What a move copied: one keyed hash per entry, so a source goes only while every entry in it is still the one the copy read.
use super::deep;
use std::cell::RefCell;
use std::collections::HashSet;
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
    // The same entries without their ctime, which a removal moves on every other name of a hard-linked file.
    loose: HashSet<u64>,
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
            let (whole, loose) = (
                stamps.stamp(named, meta, true),
                stamps.stamp(named, meta, false),
            );
            stamps.seen.insert(whole);
            if whole != loose {
                stamps.loose.insert(loose);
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

    // Asked of each entry right before it goes, when earlier removals may have moved its ctime.
    pub(crate) fn holds(&self, named: &Path, meta: &Metadata) -> bool {
        let stamp = self.stamp(named, meta, false);
        self.loose.contains(&stamp) || self.seen.contains(&stamp)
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
