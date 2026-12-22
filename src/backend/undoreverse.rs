// One step put back, only while the item is still the one the step made or moved.
use super::{ItemIdentity, Step};
use crate::backend::renamecompat::rename_path;
use crate::backend::trash;
use crate::error::{from_io, FleaError};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(crate) fn reverse(step: &Step) -> Result<Option<(ItemIdentity, ItemIdentity)>, FleaError> {
    reverse_in(
        step,
        &crate::backend::iomount::mountinfo().unwrap_or_default(),
    )
}

// The mount table is the pass's own, read once for every step.
pub(super) fn reverse_in(
    step: &Step,
    mounts: &str,
) -> Result<Option<(ItemIdentity, ItemIdentity)>, FleaError> {
    match step {
        // Back the way it came, and still refusing to clobber: something may occupy the old name now.
        // Only a RemovedEmptyDir step this entry recorded recreates a folder; a missing parent fails the rename and creates nothing.
        Step::Moved {
            from, to, after, ..
        } => {
            let current = ItemIdentity::inspect_in(to, mounts)?;
            if !after.same_item(&current) {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: to.to_string_lossy().into(),
                    msg: "the moved item was replaced, so undo left it in place".into(),
                });
            }
            rename_path(to, from)?;
            return Ok(if after.unchanged_for_move(&current) {
                Some((current, ItemIdentity::inspect_in(from, mounts)?))
            } else {
                None
            });
        }
        Step::RemovedEmptyDir { path, mode } => {
            crate::backend::mergeapply::recreate_emptied(path, *mode)?
        }
        Step::Created { path } => remove(path)?,
        Step::Linked {
            path,
            identity,
            source,
            kind,
            ..
        } => remove_link(path, identity, source, kind)?,
        Step::Copied {
            to,
            created,
            manifest,
            merge,
            ..
        } => {
            if let Some(handle) = manifest {
                // The manifest names only what the copy made, so the coarse whole-tree checks below are skipped.

                match crate::backend::copymanifest::remove_owned(handle) {
                    crate::backend::copymanifest::Outcome::Done(report)
                        if report.kept.is_empty() => {}
                    crate::backend::copymanifest::Outcome::Done(report) => {
                        return Err(crate::backend::copymanifest::undo_err(
                            to,
                            crate::backend::copymanifest::summarize(&report),
                        ));
                    }
                    // A merge top already existed, so a fallback refuses instead of taking it for something the copy made.
                    crate::backend::copymanifest::Outcome::Fallback if *merge => {
                        return Err(crate::backend::mergeapply::merge_foreign_undo(to))
                    }
                    // Unreadable before anything went: today's check, never a wider delete.
                    crate::backend::copymanifest::Outcome::Fallback => {
                        return remove_copied(to, created, mounts)
                    }
                }
            } else if *merge {
                return Err(crate::backend::mergeapply::merge_foreign_undo(to));
            } else {
                return remove_copied(to, created, mounts);
            }
        }
        Step::MadeDir { path, identity } => {
            if !identity.same_item(&ItemIdentity::inspect_in(path, mounts)?) {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: path.to_string_lossy().into(),
                    msg: "the new folder was replaced, so undo left it in place".into(),
                });
            }
            remove_empty(path)?;
        }
        Step::MadeFile { path, identity } => remove_new_file(path, identity)?,
        Step::Trashed(entry) => trash::restore(entry)?,
        Step::Mode {
            path,
            before,
            after,
            dev,
            ino,
            born,
            generation,
        } => restore_mode(path, *dev, *ino, (*born, *generation), *after, *before)?,
        // A claimed barrier never reaches a reversal; refusing here keeps it from running as a file.
        Step::Barrier => {
            return Err(FleaError {
                where_: "undo".into(),
                path: String::new(),
                msg: "That operation was too large to undo.".into(),
            })
        }
        Step::Tags {
            path,
            before,
            after,
            dev,
            ino,
            born,
            generation,
        } => crate::backend::tagsundo::reverse(
            path,
            before,
            after,
            (*dev, *ino),
            (*born, *generation),
        )?,
    }
    Ok(None)
}

// Today's whole-tree check, kept for successes and for a manifest that never verified a record.
fn remove_copied(
    to: &PathBuf,
    created: &ItemIdentity,
    mounts: &str,
) -> Result<Option<(ItemIdentity, ItemIdentity)>, FleaError> {
    if !created.unchanged_for_move(&ItemIdentity::inspect_in(to, mounts)?) {
        return Err(FleaError {
            where_: "undo".into(),
            path: to.to_string_lossy().into(),
            msg: "the copied item changed since this operation, so undo left it in place".into(),
        });
    }
    if let Some(newer) = newer_inside(to, created.changed)? {
        return Err(FleaError { where_: "undo".into(), path: newer.to_string_lossy().into(),
            msg: "something inside the copied folder changed since this operation, so undo left it in place".into() });
    }
    remove(to)?;
    Ok(None)
}

fn remove_new_file(path: &PathBuf, identity: &ItemIdentity) -> Result<(), FleaError> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?;
    if !meta.is_file()
        || meta.len() != 0
        || !identity.unchanged_for_move(&ItemIdentity::record(&meta))
    {
        return Err(FleaError {
            where_: "undo".into(),
            path: path.to_string_lossy().into(),
            msg: "the new file changed since creation, so undo left it in place".into(),
        });
    }
    std::fs::remove_file(path).map_err(|e| from_io("undo", &path.to_string_lossy(), &e))
}

// Issue 111: a directory keeps its own ctime while a file inside it is edited, and the copy sets the root mode last, so the root identity alone cannot prove the tree untouched.
pub(crate) fn newer_inside(
    root: &std::path::Path,
    copied: (i64, i64),
) -> Result<Option<PathBuf>, FleaError> {
    let meta = root
        .symlink_metadata()
        .map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Ok(None);
    }
    let entries =
        std::fs::read_dir(root).map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
        let path = entry.path();
        let meta = path
            .symlink_metadata()
            .map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?;
        // corner: a change after this walk, or inside the filesystem timestamp granularity such as tmpfs, goes unseen.
        if (meta.ctime(), meta.ctime_nsec()) > copied {
            return Ok(Some(path));
        }
        if meta.is_dir()
            && !meta.file_type().is_symlink()
            && let Some(found) = newer_inside(&path, copied)?
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

// Only ever a path this operation itself created, so a directory it made is removed with its contents.
fn remove(path: &PathBuf) -> Result<(), FleaError> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?;
    let r = if meta.is_dir() && !meta.file_type().is_symlink() {
        crate::backend::copyfile::deep::remove_deep(path, false)
    } else {
        std::fs::remove_file(path)
    };
    r.map_err(|e| from_io("undo", &path.to_string_lossy(), &e))
}

// A link undo removes only the link made, never a folder put at its name since.
fn remove_link(
    path: &Path,
    identity: &ItemIdentity,
    source: &Path,
    kind: &crate::backend::link::LinkKind,
) -> Result<(), FleaError> {
    let meta = path
        .symlink_metadata()
        .map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?;
    let current = ItemIdentity::record(&meta);
    let still_link = match kind {
        crate::backend::link::LinkKind::Hard => !meta.is_dir(),
        _ => meta.file_type().is_symlink(),
    };
    if !identity.same_item(&current) || !still_link {
        return Err(FleaError {
            where_: "undo".into(),
            path: path.to_string_lossy().into(),
            msg: "the link changed since this operation, so undo left it in place".into(),
        });
    }
    if *kind == crate::backend::link::LinkKind::Hard {
        // A hard link is removed only while its source still holds the same dev and inode.
        match source.symlink_metadata() {
            Ok(smeta) => {
                let s = ItemIdentity::record(&smeta);
                if (s.parts().0, s.parts().1) != (identity.parts().0, identity.parts().1) {
                    return Err(FleaError {
                        where_: "undo".into(),
                        path: path.to_string_lossy().into(),
                        msg: "the link source was replaced, so undo left the last name in place"
                            .into(),
                    });
                }
            }
            Err(_) => {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: path.to_string_lossy().into(),
                    msg: "the link source is gone, so undo left the last name in place".into(),
                });
            }
        }
    }
    std::fs::remove_file(path).map_err(|e| from_io("undo", &path.to_string_lossy(), &e))
}

// Only ever an empty directory this operation made.
fn remove_empty(path: &PathBuf) -> Result<(), FleaError> {
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => Err(FleaError {
            where_: "undo".to_string(),
            path: path.to_string_lossy().to_string(),
            msg: "the new folder has been filled since, so undo left it in place".to_string(),
        }),
        Err(e) => Err(from_io("undo", &path.to_string_lossy(), &e)),
    }
}

// A mode undo restores bits through the held no-follow descriptor.
pub(crate) fn restore_mode(
    path: &Path,
    dev: u64,
    ino: u64,
    born: crate::backend::filegen::Birth,
    expected: u32,
    target: u32,
) -> Result<(), FleaError> {
    crate::backend::permissions::chmod_pinned(path, dev, ino, born, expected, target).map_err(
        |msg| FleaError {
            where_: "undo".to_string(),
            path: path.to_string_lossy().to_string(),
            msg,
        },
    )
}
