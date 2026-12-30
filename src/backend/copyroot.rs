// The root of a copied folder as this copy left it: seen while the folder is still hidden, checked once its name is public.
use super::{deep, held_path, At, Progress};
use crate::backend::copymanifest::{drive_type, own_times, Tree, Writer};
use crate::backend::copystage::Folder;
use crate::backend::fsinfo::magic_of;
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::undo::ItemIdentity;
use crate::error::FleaError;
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;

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
    let Ok(held) = into.try_clone() else { return false };
    // The folder is finished and public, so a cancel no longer ends either look. This one has a descriptor of its own, which
    // stays open for as long as the drive takes.
    match drive_type(to, &AtomicBool::new(false), move || magic_of(&held_path(&held).join("."))) {
        // Change times say nothing here, so without its records neither a move nor Undo goes by the root.
        Ok(Some(magic)) if own_times(magic) => return true,
        Ok(Some(_)) => {}
        // A drive that did not answer may answer later, and the root would then vouch for items nobody looked at.
        _ => return false,
    }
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

// The end of a kept folder's name. The sweep of old hidden copies does not take a name that ends like this for one of them.
const KEPT: &str = "-kept";

// A staged folder that failed goes whole, so its name never holds part of a tree; one that will not go is journaled. One that
// holds an item which can be another program's is not removed at all.
pub(super) fn drop_folder(p: &mut Progress, dst: At, folder: &Folder, into: &std::fs::File, e: FleaError) -> FleaError {
    let mut leaf = folder.at().file_name().map(ToOwned::to_owned);
    let removed = if p.unverified_remnant() {
        if let Some(mut kept) = leaf.clone() {
            kept.push(KEPT);
            if rename_noreplace(folder.at(), &folder.at().with_file_name(&kept)).is_ok() {
                leaf = Some(kept);
            }
        }
        Err(())
    } else if stuck() {
        Err(())
    } else {
        remove_tree(folder.at())
    };
    p.partial = removed.err().and(leaf).map(|leaf| dst.named.with_file_name(leaf));
    if let Some(partial) = &p.partial {
        if let Some(writer) = p.manifest.as_mut()
            && writer.root() == dst.named
        {
            writer.relocate(partial);
        }
        // The held staged root, rather than the last child copied, owns this remainder.
        remember_root(p, into);
        want_records(p);
    }
    if let Some(durability) = p.durability.as_mut() {
        if removed.is_ok() {
            // The staged tree also contained any unfinished child publishes.
            durability.unverified_remnant = false;
        }
        durability.forget_tree(dst.named);
    }
    e
}

// A tree that stopped partway has a root older than its last file, by a clock tick or more, and a rollback refuses whatever
// is newer than the root. The root takes a fresh change time only when the copy's own records account for every item in the
// tree. Without whole records, or once cancelled, nothing vouches for the tree and the root keeps its time.
pub(super) fn mark_newest(p: &mut Progress, at: &Path, into: &std::fs::File) {
    let cancel = p.cancel;
    if p.manifest.as_mut().is_some_and(|writer| matches!(writer.holds_only(at, cancel), Tree::Untouched))
        && let Ok(meta) = into.metadata()
    {
        let _ = std::fs::set_permissions(held_path(into), meta.permissions());
    }
}

// A tree that stopped partway holds what its records say. Without them nothing vouches for the items that stay.
pub(super) fn want_records(p: &mut Progress) {
    if p.partial.is_some() && !p.manifest.as_mut().is_some_and(Writer::usable) {
        p.note_unverified_remnant();
    }
}

// Whether the folder holds other than `entries` items, itself among them, or one changed after this look at one item.
pub(super) fn changed_below(root: &Path, mark: &ItemIdentity, entries: usize) -> std::io::Result<bool> {
    let mut found = 0;
    let walked = deep::walk(root, &mut |path, _, there| {
        found += 1;
        let newer = path != root && ItemIdentity::record(there).changed_after(mark);
        if newer || found > entries { Err(deep::changed_since()) } else { Ok(()) }
    });
    match walked {
        Err(e) if deep::is_changed(&e) => Ok(true),
        walked => walked.map(|()| found != entries),
    }
}

pub(super) fn remember_root(p: &mut Progress, into: &std::fs::File) {
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = into.metadata().ok().as_ref().map(ItemIdentity::record);
    }
}

// A 0500 copy refuses removal, so a folder this run made takes the owner's bits where its mode refuses; see deeptree.rs.
pub(in crate::backend) fn remove_tree(at: &Path) -> Result<(), ()> {
    deep::remove_deep(at, true).map_err(|_| ())
}

// The root's last look before it is published, which Undo goes by.
pub(super) fn settled(into: &File) -> Option<Metadata> {
    #[cfg(test)]
    if FAIL_SETTLED.with(|v| v.replace(false)) {
        return None;
    }
    into.metadata().ok()
}

#[cfg(test)]
thread_local! {
    static FAIL_SETTLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static AFTER_PUBLISH: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

// Runs once on this thread, between the folder's public name and the second look at its root.
#[cfg(test)]
pub(crate) fn test_after_publish(hook: impl FnOnce() + 'static) {
    AFTER_PUBLISH.with(|slot| slot.set(Some(Box::new(hook))));
}

// The next folder's last look before publication fails on this thread.
#[cfg(test)]
pub(crate) fn test_fail_settled() {
    FAIL_SETTLED.with(|v| v.set(true));
}

#[cfg(test)]
thread_local! {
    static STUCK_FOLDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn stuck() -> bool {
    #[cfg(test)]
    return STUCK_FOLDER.with(|v| v.replace(false));
    #[cfg(not(test))]
    false
}

// The next failed staged folder on this thread stays, as one whose removal the drive refuses would.
#[cfg(test)]
pub(crate) fn test_stuck_folder() {
    STUCK_FOLDER.with(|v| v.set(true));
}

#[cfg(test)]
#[path = "copyroot_tests.rs"]
mod tests;
