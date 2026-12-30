// A move that failed takes its own copy back, as long as nothing but what the copy made is there.
use super::Progress;
use crate::backend::copyfile::proof::Readback;
use crate::backend::copymanifest::{Tree, Writer, UNKNOWN_DRIVE};
use crate::backend::statx::fresh::Share;
use crate::backend::undo::{leafclaim, ItemIdentity};
use std::io;
use std::path::Path;
use std::sync::atomic::AtomicBool;

// The creation records of the copy.
#[derive(Default)]
pub(crate) struct Made<'a> {
    pub(crate) records: Option<&'a mut Writer>,
}

impl Progress<'_> {
    pub(crate) fn made(&mut self) -> Made<'_> {
        Made { records: self.manifest.as_mut() }
    }
}

pub(crate) const MISSING_RECORDS: &str = "the record of this copied folder could not be read";

pub(crate) fn take_back_copy(dst: &Path, copied: &ItemIdentity, made: Made<'_>) -> Result<(), leafclaim::Refused> {
    let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
    let share = copied.share(&mounts);
    leafclaim::CopyClaims::default().remove_checked(dst, dst, copied, share == Share::Sshfs, |at, claimed| {
        if !copied.is_dir() {
            return std::fs::remove_file(at).map(|()| true).map_err(leafclaim::Refused::Io);
        }
        // The move has failed already, so verify and roll back even if it was cancelled.
        let never = AtomicBool::new(false);
        match made.records.and_then(|writer| writer.usable().then_some(writer)) {
            Some(writer) => match look(writer, dst, at, &never) {
                Tree::Untouched => {
                    let cleared = writer.try_clear(dst, at, claimed, Readback::Active(&never))
                        .map_err(|error| error.refused)?;
                    if cleared {
                        Ok(true)
                    } else {
                        Err(leafclaim::Refused::Io(io::Error::other("part of it is still there")))
                    }
                }
                Tree::Changed(_) => Ok(false),
                Tree::Unreadable => Err(leafclaim::Refused::Io(io::Error::other(UNKNOWN_DRIVE))),
            },
            None => Err(leafclaim::Refused::Io(io::Error::other(MISSING_RECORDS))),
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
