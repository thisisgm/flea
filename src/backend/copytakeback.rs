// A move that failed takes its own copy back, as long as nothing but what the copy made is there.
use super::{deep, stamps, Progress};
use crate::backend::copymanifest::{times_hold, Tree, Writer, UNKNOWN_DRIVE};
use crate::backend::statx::fresh::Share;
use crate::backend::undo::{leafclaim, ItemIdentity};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;

// What a copy made in a folder: its records, or the number of items where it has none.
#[derive(Default)]
pub(crate) struct Made<'a> {
    pub(crate) records: Option<&'a mut Writer>,
    pub(crate) entries: usize,
}

impl Progress<'_> {
    pub(crate) fn made(&mut self) -> Made<'_> {
        Made { records: self.manifest.as_mut(), entries: self.copied_entries }
    }
}

pub(crate) fn take_back_copy(dst: &Path, copied: &ItemIdentity, made: Made<'_>) -> Result<(), leafclaim::Refused> {
    let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
    let share = copied.share(&mounts);
    leafclaim::CopyClaims::default().remove(dst, copied, share == Share::Sshfs, |at, _| {
        if !copied.is_dir() {
            return std::fs::remove_file(at).map(|()| true);
        }
        // The move has failed already, so its cancel does not end the look that decides what happens to the copy.
        let never = AtomicBool::new(false);
        match made.records.and_then(|writer| writer.usable().then_some(writer)) {
            Some(writer) => match look(writer, dst, at, &never) {
                Tree::Untouched if writer.clear(dst, at) => Ok(true),
                Tree::Untouched => Err(io::Error::other("part of it is still there")),
                Tree::Changed(_) => Ok(false),
                Tree::Unreadable => Err(io::Error::other(UNKNOWN_DRIVE)),
            },
            None => without_records(dst, at, copied, (share, made.entries), &never),
        }
    })
}

// A folder that its own mode closes is looked at once more after its owner has the bits back.
fn look(writer: &mut Writer, dst: &Path, at: &Path, never: &AtomicBool) -> Tree {
    match writer.holds_only(at, never) {
        Tree::Unreadable if writer.lend(dst, at) => writer.holds_only(at, never),
        tree => tree,
    }
}

// The published root bounds the age of its children, and the copy knows how many it made. The checked tree is noted before any of
// it goes. A drive that dates items itself gives no such bound.
fn without_records(dst: &Path, at: &Path, copied: &ItemIdentity, (share, entries): (Share, usize), never: &AtomicBool) -> io::Result<bool> {
    if times_hold(at, dst, never) != Some(true) {
        return Err(io::Error::other(UNKNOWN_DRIVE));
    }
    let (_, _, _, _, _, changed, _) = copied.to_parts();
    stamps::begin();
    stamps::on(true, || share);
    let checked = deep::walk_copy(at, changed, (entries, never), &mut |name, _, meta| {
        if name != at && !meta.is_dir() && (meta.ctime(), meta.ctime_nsec()) > changed {
            return Err(deep::changed_since());
        }
        stamps::note(name, meta);
        Ok(())
    });
    let seen = stamps::take();
    match checked {
        Ok(true) => deep::remove_counting(at, true, &mut 0, seen.as_ref()).map(|()| true),
        Ok(false) => Ok(false),
        Err(e) if deep::is_changed(&e) => Ok(false),
        Err(e) => Err(e),
    }
}
