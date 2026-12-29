use super::stamps::{self, Stamps};
use super::{copy_any, deep, landed, sync, touch, Progress};
use crate::backend::{
    durable,
    renamecompat::{RenameFail, try_rename_noreplace},
    undo::{ItemIdentity, leafclaim},
};
use crate::error::{from_io, FleaError};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// Test builds only: move_any's rename answers EXDEV, so a folder takes the cross-device half on one filesystem.
#[cfg(test)]
thread_local! {
    static BEFORE_REMOVE: std::cell::RefCell<Option<RemoveFault>> = const { std::cell::RefCell::new(None) };
    static FORCE_EXDEV: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_force_exdev(force: bool) {
    FORCE_EXDEV.with(|f| f.set(force));
}

#[cfg(test)]
pub(crate) fn force_exdev() -> bool {
    FORCE_EXDEV.with(|f| f.get())
}

#[cfg(not(test))]
pub(crate) fn force_exdev() -> bool {
    false
}

// Same filesystem is a rename; a different one is copy-then-remove, and the source only goes once the copy is complete.
pub fn move_any(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    // A case twin reverses through the temp sibling, so redo shares the path the rename took.
    if crate::backend::renamecompat::is_same_item_for_move(src, dst) {
        crate::backend::renamecompat::case_twin_move(src, dst)?;
        if let Some(parent) = dst.parent() {
            touch(p, parent);
        }
        if let Some(parent) = src.parent() {
            touch(p, parent);
        }
        return Ok(());
    }
    #[cfg(test)]
    if FORCE_EXDEV.with(|f| f.get()) {
        return move_cross_device(src, dst, p);
    }
    match try_rename_noreplace(src, dst) {
        Ok(()) => {
            // One rename rewrote two directory entries, so both folders are confirmed.
            if let Some(parent) = dst.parent() {
                touch(p, parent);
            }
            if let Some(parent) = src.parent() {
                touch(p, parent);
            }
            Ok(())
        }
        Err(RenameFail::CopyEligible(_)) => move_cross_device(src, dst, p),
        Err(RenameFail::Hard(e) | RenameFail::Linked(e)) => Err(from_io("rename", &dst.to_string_lossy(), &e)),
    }
}

// The copy's folders are confirmed before the source goes, or a crash before the caller's flush loses the file.
pub(crate) fn move_cross_device(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    move_cross_device_checked(src, dst, p).map_err(|failure| failure.error)
}

pub(crate) fn move_cross_device_checked(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), Unmoved> {
    copy_any(src, dst, p).map_err(|error| Unmoved {
        error,
        copy_to_undo: false,
        retry_safe: p.partial.is_none() && !p.unverified_remnant(),
    })?;
    let seen = stamps::take();
    // An unconfirmed copy is journaled like a partial one, so undo can take it back while the source stays whole.
    if let Err(e) = confirm_dest(p, dst) {
        p.partial = Some(dst.to_path_buf());
        return Err(Unmoved { error: e, copy_to_undo: true, retry_safe: false });
    }
    if let Err(e) = finish_move(src, dst, seen.as_ref(), p.durability.as_deref_mut()) {
        if e.copy_to_undo {
            p.partial = Some(dst.to_path_buf());
        }
        return Err(e);
    }
    if let Some(parent) = src.parent() {
        touch(p, parent);
    }
    Ok(())
}

// Where a move's removal of its source stopped: before anything went, at a failed look (nothing went, and the copy
// stays), or partway through a folder.
pub(crate) enum Unremoved {
    Whole(FleaError),
    Unsure(FleaError),
    Part(FleaError),
}

// A move whose source would not go; copy_to_undo marks a whole source whose copy would not go back either.
pub(crate) struct Unmoved {
    pub error: FleaError,
    pub copy_to_undo: bool,
    // A retry needs the whole source and a destination the failed move did not leave behind.
    pub retry_safe: bool,
}

// A source wholly kept takes its copy back; one removed partway leaves the copy as the only whole one.
pub(crate) fn finish_move(
    src: &Path,
    dst: &Path,
    seen: Option<&Stamps>,
    durability: Option<&mut durable::Durability>,
) -> Result<(), Unmoved> {
    // The source goes only while the destination shows the same kind and, for a file, every byte.
    let copied = landed::same_as_source(src, dst).map_err(|e| Unmoved {
        error: e.error("move", dst),
        copy_to_undo: true,
        retry_safe: false,
    })?;
    // Anything added or edited since the copy read it has no other home, so both names stay.
    if let Err(e) = seen.map_or(Ok(()), |seen| seen.unchanged(src)) {
        return Err(Unmoved {
            error: both_kept(src, &e),
            copy_to_undo: true,
            retry_safe: false,
        });
    }
    match remove_moved(src, seen) {
        Ok(()) => Ok(()),
        Err(Unremoved::Unsure(error) | Unremoved::Part(error)) => Err(Unmoved {
            error,
            copy_to_undo: false,
            retry_safe: false,
        }),
        Err(Unremoved::Whole(mut error)) => {
            let retry_safe = match take_back_copy(dst, &copied) {
                Ok(()) => {
                    if let Some(durability) = durability {
                        durability.forget_tree(dst);
                    }
                    true
                }
                Err(leafclaim::Refused::Replaced) => {
                    error.msg.push_str("; the destination changed, so it was left alone");
                    false
                }
                Err(cleanup) => {
                    error.msg.push_str(&format!("; the copy could not be removed: {cleanup}"));
                    false
                }
            };
            // A name we could not take back may now belong to someone else. Do not journal it for deletion.
            Err(Unmoved {
                error,
                copy_to_undo: false,
                retry_safe,
            })
        }
    }
}

fn take_back_copy(dst: &Path, copied: &Metadata) -> Result<(), leafclaim::Refused> {
    let copied_id = ItemIdentity::record(copied);
    let current = dst.symlink_metadata().map_err(leafclaim::Refused::Io)?;
    if !copied_id.unchanged_for_move(&ItemIdentity::record(&current)) {
        return Err(leafclaim::Refused::Replaced);
    }
    if !copied.is_dir() {
        return leafclaim::remove(dst, |there| copied_id.unedited(there)).map(drop);
    }

    // Claim the directory before walking it. Take back only the children still matching that walk.
    leafclaim::remove_with(dst, |private| {
        let at = private.item();
        if !copied_id.unedited(&ItemIdentity::record(&at.symlink_metadata()?)) {
            return Ok(false);
        }
        let changed = (copied.ctime(), copied.ctime_nsec());
        stamps::begin();
        let checked = deep::walk(&at, &mut |name, _, meta| {
            if name != at && (meta.ctime(), meta.ctime_nsec()) > changed {
                return Err(deep::changed_since());
            }
            stamps::note(name, meta);
            Ok(())
        });
        let seen = stamps::take();
        if let Err(e) = checked {
            return if deep::is_changed(&e) { Ok(false) } else { Err(e) };
        }
        deep::remove_counting(&at, true, &mut 0, seen.as_ref()).map(|()| true)
    })
    .map(drop)
}

// The sentence for a source that stays because it no longer matches its copy, or could not be read to tell.
pub(crate) fn both_kept(src: &Path, e: &std::io::Error) -> FleaError {
    let mut error = from_io("move", &src.to_string_lossy(), e);
    error.msg.push_str("; both kept");
    error
}

// The folder must let this process take the item out; a sticky folder only lets the item's owner or its own.
pub(crate) fn movable(src: &Path) -> Result<(), FleaError> {
    let meta = src
        .symlink_metadata()
        .map_err(|e| from_io("move", &src.to_string_lossy(), &e))?;
    match src.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        Some(parent) => deep::removable_from(parent, &meta)
            .map_err(|e| from_io("move", &src.to_string_lossy(), &e)),
        None => Ok(()),
    }
}

// Whole only when the source is still there and nothing of it went; one already gone leaves its copy the whole one.
#[cfg(test)]
type RemoveFault = Box<dyn FnOnce(&Path) -> Unremoved>;

#[cfg(test)]
pub(crate) fn test_before_remove(fault: impl FnOnce(&Path) -> Unremoved + 'static) {
    BEFORE_REMOVE.with(|hook| *hook.borrow_mut() = Some(Box::new(fault)));
}

pub(crate) fn remove_moved(src: &Path, seen: Option<&Stamps>) -> Result<(), Unremoved> {
    #[cfg(test)]
    if let Some(fault) = BEFORE_REMOVE.with(|hook| hook.borrow_mut().take()) {
        return Err(fault(src));
    }
    let mut gone = 0;
    let mut changed = false;
    let removed = movable(src).and_then(|()| {
        deep::remove_counting(src, false, &mut gone, seen).map_err(|e| {
            changed = deep::is_changed(&e);
            from_io("move", &src.to_string_lossy(), &e)
        })
    });
    removed.map_err(|e| match (gone, src.symlink_metadata().is_ok()) {
        // A failed look says nothing about who has files in the copy by now, so nobody takes it back, Undo neither.
        (0, true) if seen.is_some_and(|seen| seen.unsure.get()) => Unremoved::Unsure(FleaError {
            msg: format!("{}; both kept", e.msg),
            ..e
        }),
        (0, true) => Unremoved::Whole(e),
        (0, false) => Unremoved::Part(e),
        _ => Unremoved::Part(FleaError {
            msg: format!(
                "{}; part of it was removed, and {}",
                e.msg,
                if changed {
                    "the rest stays where it was"
                } else {
                    "the copy holds all of it"
                }
            ),
            ..e
        }),
    })
}

// The folders copy_any touched; held files settle first so the source goes only after the bytes.
fn confirm_dest(p: &mut Progress, dst: &Path) -> Result<(), FleaError> {
    sync::settle(p.durability.as_deref_mut(), &[dst]).map_err(|_| unconfirmed(dst))
}

// One unconfirmed copy keeps its source, so a crash never loses the file.
fn unconfirmed(dst: &Path) -> FleaError {
    FleaError {
        where_: "move".to_string(),
        path: dst.to_string_lossy().to_string(),
        msg: crate::backend::durable::DIR_UNCONFIRMED.to_string(),
    }
}
