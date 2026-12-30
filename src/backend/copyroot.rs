// The root of a copied folder as this copy left it: seen while the folder is still hidden, checked once its name is public.
use super::{cancelled, deep, held_path, At, Progress};
use super::proof::Readback;
use crate::backend::unheld;
use crate::backend::copymanifest::{drive_type, own_times, Tree, Writer};
use crate::backend::copystage::Folder;
use crate::backend::fsinfo::magic_of;
use crate::backend::renamecompat::rename_noreplace;
use crate::backend::undo::{ItemIdentity, leafclaim::{self, CopyClaims, Refused}};
use crate::error::{io_message, FleaError};
use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io::{self, ErrorKind};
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
// all older than the settled root and as many as the copy made. Per-item records are still required for deletion.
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
    match changed_below(&root, before, p.copied_entries, &AtomicBool::new(false)) {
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

// The end of a kept item's name. The sweep of old hidden copies does not take a name that ends like this for one of them.
const KEPT: &str = "-kept";
// How many taken names are passed over before the hidden one stays.
const KEPT_TRIES: u32 = 100;

// Gives a hidden item that stays a name no sweep takes. The answer is the leaf it has then, and why the rename failed.
pub(super) fn set_aside(at: &Path) -> (Option<OsString>, Option<String>) {
    let Some(leaf) = at.file_name() else { return (None, None) };
    let mut tries = 0;
    let refused = loop {
        let mut kept = leaf.to_os_string();
        if tries > 0 {
            kept.push(format!("-{tries}"));
        }
        kept.push(KEPT);
        match rename_kept(at, &at.with_file_name(&kept)) {
            Ok(()) => return (Some(kept), None),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && tries < KEPT_TRIES => tries += 1,
            Err(e) => break e,
        }
    };
    let why = format!("; it could not be renamed to keep it: {}", io_message(&refused));
    (Some(leaf.to_os_string()), Some(why))
}

fn rename_kept(at: &Path, kept: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(errno) = FAIL_KEEP.with(|v| v.take()) {
        return Err(std::io::Error::from_raw_os_error(errno));
    }
    rename_noreplace(at, kept)
}

pub(super) fn cleanup_error(e: &mut FleaError, error: &Refused) {
    e.msg.push_str(&format!("; cleanup failed: {error}"));
    if let Refused::Kept(leafclaim::Retained(_, return_error)) = error {
        e.msg.push_str(&format!(": {}", io_message(return_error)));
    }
}

pub(super) fn kept_cleanup(p: &mut Progress, error: Refused, mut e: FleaError) -> FleaError {
    p.note_unverified_remnant();
    if let Refused::Kept(leafclaim::Retained(kept, _)) = error {
        p.partial = kept.0;
        // Publishing an enclosing tree would move the claim away from its recovery record.
        e.where_ = unheld::RETAINED.into();
    }
    e
}

// Takes back what this copy made by its records. Inside a claimed root, the child names are already isolated.
fn clear_folder(p: &mut Progress, named: &Path, at: &Path, into: &File) -> Result<(), Refused> {
    let discarding_cancelled_copy = cancelled(p);
    let owned = ItemIdentity::record(&into.metadata().map_err(Refused::Io)?);
    CopyClaims::default().remove_checked(at, named, &owned, false, |at, claimed| {
        if let Some(writer) = p.manifest.as_mut() && writer.usable() {
            let readback = if discarding_cancelled_copy {
                Readback::cleanup()
            } else {
                Readback::Active(p.cancel)
            };
            return writer.try_clear(named, at, claimed, readback).map_err(|error| {
                if error.unverified {
                    p.note_unverified_remnant();
                    if let Some(durability) = p.durability.as_mut() {
                        durability.landed = None;
                    }
                }
                error.refused
            });
        }
        std::fs::remove_dir(at).map(|()| true).map_err(Refused::Io)
    })
}

fn same_root(at: &Path, into: &File) -> bool {
    into.metadata().is_ok_and(|meta| at.symlink_metadata().is_ok_and(|now|
        ItemIdentity::record(&meta).same_item(&ItemIdentity::record(&now))))
}

pub(super) fn cancel_folder(p: &mut Progress, dst: At, into: &File, mut e: FleaError) -> FleaError {
    match clear_folder(p, dst.named, dst.at, into) {
        Ok(()) => {
            p.partial = None;
            if let Some(durability) = p.durability.as_mut() {
                durability.forget_tree(dst.named);
            }
        }
        Err(error) => {
            if matches!(error, Refused::Kept(..)) {
                super::cleanup_error(&mut e, &error);
                return super::kept_cleanup(p, error, e);
            }
            let still_here = same_root(dst.at, into);
            if p.unverified_remnant() {
                return super::regular::retain_unverified(p, still_here.then(|| dst.named.to_path_buf()), e);
            }
            if !matches!(error, Refused::Replaced) || !still_here {
                super::cleanup_error(&mut e, &error);
            }
            if still_here {
                p.partial = Some(dst.named.to_path_buf());
                remember_root(p, into);
            } else {
                p.note_unverified_remnant();
            }
        }
    }
    e
}

// A staged folder that failed can be kept under a stable name only while it is still the one this copy made.
pub(super) fn drop_folder(p: &mut Progress, dst: At, folder: &Folder, into: &File, mut e: FleaError) -> FleaError {
    // The staged folder never published, so none of its recorded public paths can be flushed.
    if let Some(durability) = p.durability.as_mut() {
        durability.forget_tree(dst.named);
    }
    if e.where_ == unheld::RETAINED || p.unverified_remnant() && p.partial.is_some() {
        return e;
    }
    let unverified_before = p.unverified_remnant();
    let result = if unverified_before || stuck() {
        Err(Refused::Io(io::Error::other("the unfinished folder was left in place")))
    } else {
        clear_folder(p, dst.named, folder.at(), into)
    };
    p.partial = None;
    match result {
        Ok(()) => {
            if let Some(durability) = p.durability.as_mut() {
                durability.unverified_remnant = false;
            }
        }
        Err(error) => {
            if matches!(error, Refused::Kept(..)) {
                super::cleanup_error(&mut e, &error);
                return super::kept_cleanup(p, error, e);
            }
            let still_here = same_root(folder.at(), into);
            if !unverified_before && p.unverified_remnant() {
                let path = if still_here {
                    let (leaf, failed) = set_aside(folder.at());
                    if let Some(why) = failed {
                        e.msg.push_str(&why);
                    }
                    leaf.map(|leaf| dst.named.with_file_name(leaf))
                } else {
                    None
                };
                return super::regular::retain_unverified(p, path, e);
            }
            if !matches!(error, Refused::Replaced) || !still_here {
                super::cleanup_error(&mut e, &error);
            }
            if still_here {
                let (leaf, failed) = set_aside(folder.at());
                p.partial = leaf.map(|leaf| dst.named.with_file_name(leaf));
                if let Some(why) = failed {
                    e.msg.push_str(&why);
                }
                if let Some(partial) = &p.partial
                    && let Some(writer) = p.manifest.as_mut()
                    && writer.root() == dst.named
                {
                    writer.relocate(partial);
                }
                remember_root(p, into);
                want_records(p);
            } else {
                p.note_unverified_remnant();
            }
        }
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

// Whether the folder holds other than `entries` items, itself among them, or one changed after this look at one item. The look
// ends at the first name too many and at a cancel, which is an error.
pub(super) fn changed_below(root: &Path, mark: &ItemIdentity, entries: usize, cancel: &AtomicBool) -> std::io::Result<bool> {
    let walked = deep::walk_exact(root, (entries, cancel), &mut |path, _, there| {
        let newer = path != root && ItemIdentity::record(there).changed_after(mark);
        if newer { Err(deep::changed_since()) } else { Ok(()) }
    });
    match walked {
        Err(e) if deep::is_changed(&e) => Ok(true),
        walked => walked.map(|whole| !whole),
    }
}

pub(super) fn remember_root(p: &mut Progress, into: &std::fs::File) {
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = into.metadata().ok().as_ref().map(ItemIdentity::record);
    }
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
    static FAIL_KEEP: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

// The next rename of a hidden item to its kept name answers this errno on this thread.
#[cfg(test)]
pub(crate) fn test_fail_keep(errno: i32) {
    FAIL_KEEP.with(|v| v.set(Some(errno)));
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
#[cfg(test)]
#[path = "copyroot_owned_tests.rs"]
mod owned_tests;

#[cfg(test)]
#[path = "copyroot_r14_tests.rs"]
mod r14_tests;
