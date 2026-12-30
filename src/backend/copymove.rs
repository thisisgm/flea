use super::stamps::{self, Stamps};
use super::{copy_seen_at, deep, here, landed, sync, touch, At, Progress};

#[path = "copytakeback.rs"]
mod takeback;
pub(crate) use takeback::{take_back_copy, Made};
use crate::backend::{
    copymanifest::Verdict,
    durable,
    renamecompat::{RenameFail, try_rename_noreplace},
    undo::{ItemIdentity, leafclaim},
};
use crate::error::{from_io, FleaError};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[cfg(test)]
type ConfirmHook = Box<dyn FnOnce(&Path)>;

// Test builds only: move_any's rename answers EXDEV, so a folder takes the cross-device half on one filesystem.
#[cfg(test)]
thread_local! {
    static BEFORE_REMOVE: std::cell::RefCell<Option<RemoveFault>> = const { std::cell::RefCell::new(None) };
    static BEFORE_CONFIRM: std::cell::RefCell<Option<ConfirmHook>> = const { std::cell::RefCell::new(None) };
    static FORCE_EXDEV: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_before_confirm(hook: impl FnOnce(&Path) + 'static) { BEFORE_CONFIRM.with(|s| *s.borrow_mut() = Some(Box::new(hook))); }
#[cfg(test)]
pub(crate) fn test_force_exdev(force: bool) { FORCE_EXDEV.with(|f| f.set(force)); }
#[cfg(test)]
pub(crate) fn force_exdev() -> bool { FORCE_EXDEV.with(|f| f.get()) }
#[cfg(not(test))]
pub(crate) fn force_exdev() -> bool { false }

fn touch_move_parents(p: &mut Progress, src: &Path, dst_at: At<'_>) {
    if let Some(parent) = dst_at.at.parent() { touch(p, parent); }
    if let Some(parent) = src.parent() { touch(p, parent); }
}

// Same filesystem is a rename; a different one is copy-then-remove, and the source only goes once the copy is complete.
pub fn move_any(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    let pinned = crate::backend::opsreq::destdir::resolve_held_existing(dst).map_err(|e| e.to_write_error("move", dst))?;
    let dst_at = At { at: pinned.path(), named: dst };
    let outcome = move_any_at(src, dst_at, p);
    if pinned.is_pinned() { sync::release_pinned_durability(p, dst_at); }
    outcome
}

pub(crate) fn move_any_at(src: &Path, dst_at: At<'_>, p: &mut Progress) -> Result<(), FleaError> {
    let dst = dst_at.named;
    // A case twin reverses through the temp sibling, so redo shares the path the rename took.
    if crate::backend::renamecompat::is_same_item_for_move(src, dst_at.at) {
        crate::backend::renamecompat::case_twin_move(src, dst_at.at)?;
        touch_move_parents(p, src, dst_at);
        return Ok(());
    }
    #[cfg(test)]
    if FORCE_EXDEV.with(|f| f.get()) {
        return move_cross_device_checked_at(src, dst_at, p).map_err(|failure| failure.error);
    }
    match try_rename_noreplace(src, dst_at.at) {
        Ok(()) => {
            // One rename rewrote two directory entries, so both folders are confirmed.
            touch_move_parents(p, src, dst_at);
            Ok(())
        }
        Err(RenameFail::CopyEligible(_)) => move_cross_device_checked_at(src, dst_at, p).map_err(|failure| failure.error),
        Err(RenameFail::Hard(e) | RenameFail::Linked(e)) => Err(from_io("rename", &dst.to_string_lossy(), &e)),
    }
}

// The copy's folders are confirmed before the source goes, or a crash before the caller's flush loses the file.
#[cfg(test)]
pub(crate) fn move_cross_device(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    move_cross_device_checked(src, dst, p).map_err(|failure| failure.error)
}

#[cfg(test)]
pub(crate) fn move_cross_device_checked(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), Unmoved> {
    let pinned = crate::backend::opsreq::destdir::resolve_held_existing(dst).map_err(|e| Unmoved {
        error: e.to_write_error("move", dst),
        copy_to_undo: false,
        retry_safe: true,
    })?;
    let dst_at = At { at: pinned.path(), named: dst };
    let outcome = move_cross_device_checked_at(src, dst_at, p);
    if pinned.is_pinned() { sync::release_pinned_durability(p, dst_at); }
    outcome
}

pub(crate) fn move_cross_device_checked_at(src: &Path, dst: At<'_>, p: &mut Progress) -> Result<(), Unmoved> {
    p.for_move = true;
    copy_seen_at(src, dst, p, None).map_err(|error| Unmoved {
        error,
        copy_to_undo: false,
        retry_safe: p.partial.is_none() && !p.unverified_remnant(),
    })?;
    let seen = stamps::take();
    let mut published = p.durability.as_mut().and_then(|d| d.landed.take());
    if let Err(error) = all_shown(p, dst.named) {
        let copy_to_undo = retain_copy(p, dst.named, published);
        return Err(Unmoved { error, copy_to_undo, retry_safe: false });
    }
    #[cfg(test)]
    if let Some(hook) = BEFORE_CONFIRM.with(|slot| slot.borrow_mut().take()) {
        hook(dst.at);
    }
    // An unconfirmed copy is journaled like a partial one, so undo can take it back while the source stays whole.
    if let Err(e) = confirm_dest(p, dst) {
        let copy_to_undo = retain_copy(p, dst.named, published);
        return Err(Unmoved { error: e, copy_to_undo, retry_safe: false });
    }
    if let Err(mut failure) = check_source(src, seen.as_ref(), p.cancel) {
        failure.copy_to_undo = retain_copy(p, dst.named, published);
        return Err(failure);
    }
    if let Err(error) = verify_copied_tree_at(p, dst, &mut published) {
        let copy_to_undo = retain_copy(p, dst.named, published);
        return Err(Unmoved { error, copy_to_undo, retry_safe: false });
    }
    let made = Made { records: p.manifest.as_mut() };
    if let Err(e) = remove_published_move(src, dst, seen.as_ref(), p.durability.as_deref_mut(), (published.as_ref(), made)) {
        if e.copy_to_undo {
            retain_copy(p, dst.named, published);
        }
        return Err(e);
    }
    if let Some(durability) = p.durability.as_mut() {
        durability.landed = published;
    }
    if let Some(parent) = src.parent() {
        touch(p, parent);
    }
    Ok(())
}

// A link that the drive hides can be another program's by now, and then the source is the only one there is.
pub(crate) fn all_shown(p: &Progress, dst: &Path) -> Result<(), FleaError> {
    if !p.unverified_remnant() {
        return Ok(());
    }
    Err(FleaError {
        where_: "move".into(),
        path: flea::bytename::path_text(dst).into_owned(),
        msg: "the drive did not show where a copied link leads; both kept".into(),
    })
}

pub(crate) fn verify_copied_tree(p: &mut Progress, dst: &Path, published: &mut Option<ItemIdentity>) -> Result<(), FleaError> {
    verify_copied_tree_at(p, here(dst), published)
}

fn verify_copied_tree_at(p: &mut Progress, dst: At<'_>, published: &mut Option<ItemIdentity>) -> Result<(), FleaError> {
    if p.tree.is_none() || published.as_ref().is_some_and(|item| !item.is_dir()) {
        return Ok(());
    }
    let cancel = p.cancel;
    let checked = match p.manifest.as_mut().map_or(Verdict::Fallback, |writer| writer.verify(dst.at, cancel)) {
        Verdict::Verified(refreshed) => {
            if refreshed.is_some() {
                *published = refreshed;
            }
            Ok(())
        }
        Verdict::Fallback => Err(std::io::Error::other(takeback::MISSING_RECORDS)),
        Verdict::ContentUnverified => {
            p.note_unverified_remnant();
            *published = None;
            Err(super::deep::changed_since())
        }
        Verdict::Rejected(error, restored) => {
            if restored.is_some() {
                *published = restored;
            }
            Err(error)
        }
    };
    checked.map_err(|error| {
        if error.kind() == std::io::ErrorKind::Interrupted && super::cancelled(p) {
            return FleaError { where_: "move".into(), ..super::cancel_err(dst.named) };
        }
        let mut reported = from_io("move", &flea::bytename::path_text(dst.named), &error);
        reported.msg.push_str("; both kept");
        reported
    })
}

fn retain_copy(p: &mut Progress, dst: &Path, published: Option<ItemIdentity>) -> bool {
    match (p.durability.as_mut(), published) {
        (Some(durability), Some(identity)) => durability.landed = Some(identity),
        (None, _) => {}
        _ => return false,
    }
    p.partial = Some(dst.to_path_buf());
    true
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
#[cfg(test)]
pub(crate) fn finish_move(
    src: &Path,
    dst: &Path,
    seen: Option<&Stamps>,
    durability: Option<&mut durable::Durability>,
) -> Result<(), Unmoved> {
    check_source(src, seen, &AtomicBool::new(false))?;
    let pinned = crate::backend::opsreq::destdir::resolve_held_existing(dst).map_err(|e| Unmoved {
        error: e.to_write_error("move", dst),
        copy_to_undo: false,
        retry_safe: false,
    })?;
    remove_published_move(src, At { at: pinned.path(), named: dst }, seen, durability, (None, Made::default()))
}

// One file: a folder comes with what its copy made, and goes through move_cross_device_checked.
pub(crate) fn finish_published_move(
    src: &Path,
    dst: &Path,
    seen: Option<&Stamps>,
    durability: Option<&mut durable::Durability>,
    published: Option<&ItemIdentity>,
) -> Result<(), Unmoved> {
    check_source(src, seen, &AtomicBool::new(false))?;
    let pinned = crate::backend::opsreq::destdir::resolve_held_existing(dst).map_err(|e| Unmoved {
        error: e.to_write_error("move", dst),
        copy_to_undo: false,
        retry_safe: false,
    })?;
    remove_published_move(src, At { at: pinned.path(), named: dst }, seen, durability, (published, Made::default()))
}

fn check_source(src: &Path, seen: Option<&Stamps>, cancel: &AtomicBool) -> Result<(), Unmoved> {
    // Anything added or edited since the copy read it has no other home, so both names stay.
    seen.map_or(Ok(()), |seen| seen.unchanged(src, cancel)).map_err(|error| Unmoved {
        error: both_kept(src, &error), copy_to_undo: true, retry_safe: false,
    })
}

fn remove_published_move(
    src: &Path,
    dst: At<'_>,
    seen: Option<&Stamps>,
    durability: Option<&mut durable::Durability>,
    (published, made): (Option<&ItemIdentity>, Made<'_>),
) -> Result<(), Unmoved> {
    let copied = landed::same_as_source(src, dst.at).map_err(|e| Unmoved {
        error: e.error("move", dst.named),
        copy_to_undo: published.is_none() && durability.is_none(),
        retry_safe: false,
    })?;
    let current = ItemIdentity::record(&copied);
    if published.map_or(durability.is_some(), |was| !was.unchanged_for_move(&current)) {
        return Err(Unmoved {
            error: FleaError {
                where_: "move".into(),
                path: dst.named.to_string_lossy().into(),
                msg: "the destination changed during the move; both kept".into(),
            },
            copy_to_undo: false,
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
            let retry_safe = match take_back_copy(dst.at, published.unwrap_or(&current), made) {
                Ok(()) => {
                    if let Some(durability) = durability {
                        durability.forget_tree(dst.named);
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
fn confirm_dest(p: &mut Progress, dst: At<'_>) -> Result<(), FleaError> {
    if dst.at != dst.named && let Some(parent) = dst.at.parent() { touch(p, parent); }
    let settled = sync::settle(p.durability.as_deref_mut(), &[dst.at]).map_err(|_| unconfirmed(dst.named));
    if dst.at != dst.named && let Some(d) = p.durability.as_deref_mut() && let Some(pp) = dst.at.parent() { d.forget_tree(pp); }
    settled
}

// One unconfirmed copy keeps its source, so a crash never loses the file.
fn unconfirmed(dst: &Path) -> FleaError {
    FleaError {
        where_: "move".to_string(),
        path: dst.to_string_lossy().to_string(),
        msg: crate::backend::durable::DIR_UNCONFIRMED.to_string(),
    }
}
