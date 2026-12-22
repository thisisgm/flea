use super::{copy_any, deep, landed, touch, Progress};
use crate::backend::{
    durable,
    renamecompat::{try_rename_noreplace, RenameFail},
};
use crate::error::{from_io, FleaError};
use std::path::Path;

// Test builds only: move_any's rename answers EXDEV, so a folder takes the cross-device half on one filesystem.
#[cfg(test)]
thread_local! {
    static FORCE_EXDEV: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_force_exdev(force: bool) {
    FORCE_EXDEV.with(|f| f.set(force));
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
        Err(RenameFail::Hard(e)) => Err(from_io("rename", &dst.to_string_lossy(), &e)),
    }
}

// The copy's folders are confirmed before the source goes, or a crash before the caller's flush loses the file.
pub(crate) fn move_cross_device(src: &Path, dst: &Path, p: &mut Progress) -> Result<(), FleaError> {
    copy_any(src, dst, p)?;
    // An unconfirmed copy is journaled like a partial one, so undo can take it back while the source stays whole.
    if let Err(e) = confirm_dest(p, dst) {
        p.partial = Some(dst.to_path_buf());
        return Err(e);
    }
    if let Err(e) = finish_move(src, dst, p.durability.as_deref_mut()) {
        if e.copy_to_undo {
            p.partial = Some(dst.to_path_buf());
        }
        return Err(e.error);
    }
    if let Some(parent) = src.parent() {
        touch(p, parent);
    }
    Ok(())
}

// Where a move's removal of its source stopped: before anything went, or partway through a folder.
pub(crate) enum Unremoved {
    Whole(FleaError),
    Part(FleaError),
}

// A move whose source would not go; copy_to_undo marks a whole source whose copy would not go back either.
pub(crate) struct Unmoved {
    pub error: FleaError,
    pub copy_to_undo: bool,
}

// A source wholly kept takes its copy back; one removed partway leaves the copy as the only whole one.
pub(crate) fn finish_move(
    src: &Path,
    dst: &Path,
    durability: Option<&mut durable::Durability>,
) -> Result<(), Unmoved> {
    // The source goes only while the destination shows the same kind and, for a file, every byte.
    if let Err(e) = landed::same_as_source(src, dst) {
        return Err(Unmoved {
            error: e.error("move", dst),
            copy_to_undo: true,
        });
    }
    match remove_moved(src) {
        Ok(()) => Ok(()),
        Err(Unremoved::Part(error)) => Err(Unmoved {
            error,
            copy_to_undo: false,
        }),
        Err(Unremoved::Whole(error)) => {
            let copy_to_undo = deep::remove_deep(dst, true).is_err();
            if let (false, Some(durability)) = (copy_to_undo, durability) {
                durability.forget_tree(dst);
            }
            Err(Unmoved {
                error,
                copy_to_undo,
            })
        }
    }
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
pub(crate) fn remove_moved(src: &Path) -> Result<(), Unremoved> {
    let mut gone = 0;
    let removed = movable(src).and_then(|()| {
        let meta = src
            .symlink_metadata()
            .map_err(|e| from_io("move", &src.to_string_lossy(), &e))?;
        let r = if meta.is_dir() {
            deep::remove_counting(src, false, &mut gone)
        } else {
            std::fs::remove_file(src)
        };
        r.map_err(|e| from_io("move", &src.to_string_lossy(), &e))
    });
    removed.map_err(|e| match (gone, src.symlink_metadata().is_ok()) {
        (0, true) => Unremoved::Whole(e),
        (0, false) => Unremoved::Part(e),
        _ => Unremoved::Part(FleaError {
            msg: format!(
                "{}; part of it was removed, and the copy holds all of it",
                e.msg
            ),
            ..e
        }),
    })
}

// The folders copy_any touched; held files settle first so the source goes only after the bytes.
fn confirm_dest(p: &mut Progress, dst: &Path) -> Result<(), FleaError> {
    let failed = match p.durability.as_mut() {
        Some(durability) => durability.flush_dirs_for(dst).is_err(),
        None => dst
            .parent()
            .map(crate::backend::durable::fsync_dir)
            .unwrap_or(Ok(()))
            .is_err(),
    };
    if failed {
        return Err(unconfirmed(dst));
    }
    Ok(())
}

// One unconfirmed copy keeps its source, so a crash never loses the file.
fn unconfirmed(dst: &Path) -> FleaError {
    FleaError {
        where_: "move".to_string(),
        path: dst.to_string_lossy().to_string(),
        msg: crate::backend::durable::DIR_UNCONFIRMED.to_string(),
    }
}
