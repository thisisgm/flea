// The root of a copied folder as this copy left it: seen while the folder is still hidden, checked once its name is public.
use super::{changed_below, held_path, Progress};
use crate::backend::copymanifest::{own_times, Writer};
use crate::backend::fsinfo::magic_of;
use crate::backend::iomount;
use crate::backend::undo::ItemIdentity;
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// The rename to the public name moves the root's change time, so the root is read again after it. Another writer can reach
// the folder before that second look, and a root read then would vouch for what they put there. The first look stands
// instead, which no later check matches, so a move keeps its source and Undo leaves the folder alone.
pub(super) fn remember_published(p: &mut Progress, (into, to): (&File, &Path), settled: Option<Metadata>, staged: bool) {
    #[cfg(test)]
    if let Some(hook) = AFTER_PUBLISH.with(|slot| slot.take()) {
        hook();
    }
    if p.durability.is_none() {
        return;
    }
    let landed = settled.map(|settled| {
        let before = ItemIdentity::record(&settled);
        let now = if staged { into.metadata().ok() } else { None };
        now.filter(|now| now.mode() == settled.mode())
            .map(|now| ItemIdentity::record(&now))
            .filter(|now| only_renamed(p, (into, to), (&before, settled.mode()), now))
            .unwrap_or(before)
    });
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = landed;
    }
}

// A rename leaves the date alone, and an entry that comes or goes moves it. A date put back shows in the entries, which are
// all older than the settled root and as many as the copy made. Whole records do not excuse the look: the history's size cap
// can take them, and the root is then all that Undo has to go by.
fn only_renamed(p: &mut Progress, (into, to): (&File, &Path), (before, mode): (&ItemIdentity, u32), now: &ItemIdentity) -> bool {
    if !before.unedited(now) {
        return false;
    }
    if !now.changed_after(before) {
        return true;
    }
    // The dot makes the walk start in the held folder rather than at the link that names it.
    let root = held_path(into).join(".");
    match drive_type(into, to) {
        // A drive that did not answer may answer later, and the root would then vouch for items nobody looked at.
        None => return false,
        // Change times say nothing here, so without its records neither a move nor Undo goes by the root.
        Some(magic) if own_times(magic) => return true,
        Some(_) => {}
    }
    // The folder is finished and public, so a cancel no longer ends this look.
    match changed_below(&root, before, p.copied_entries) {
        Ok(changed) => !changed,
        // A folder its own mode closes is left to the records. Undo cannot look inside it without them, and refuses. Any
        // other refusal can be gone by then, so it proves nothing.
        Err(e) => {
            e.kind() == ErrorKind::PermissionDenied
                && mode & 0o500 != 0o500
                && p.manifest.as_mut().is_some_and(Writer::usable)
        }
    }
}

// The type of the held folder's drive, given up on in time where the drive its name is on can stop answering. The look has
// a descriptor of its own, which stays open for as long as the drive takes.
fn drive_type(into: &File, to: &Path) -> Option<i64> {
    let (held, mounts) = (into.try_clone().ok()?, iomount::mount_table().ok()?);
    iomount::call_nofollow_in(to, &mounts, "copy", move || magic_of(&held_path(&held).join("."))).ok()?
}

#[cfg(test)]
thread_local! {
    static AFTER_PUBLISH: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

// Runs once on this thread, between the folder's public name and the second look at its root.
#[cfg(test)]
pub(crate) fn test_after_publish(hook: impl FnOnce() + 'static) {
    AFTER_PUBLISH.with(|slot| slot.set(Some(Box::new(hook))));
}

#[cfg(test)]
#[path = "copyroot_tests.rs"]
mod tests;
