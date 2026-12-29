// One step put back, only while the item is still the one the step made or moved.
use super::leafclaim::{self, Refused};
use super::pair::Freed;
use super::{ItemIdentity, Step, PASTE_OP};
use crate::backend::copyfile::{deep, stamps};
use crate::backend::link::{self, LinkKind, Unlike};
use crate::backend::redo::undone_in;
use crate::backend::renamecompat::rename_path;
use crate::backend::statx::fresh::Share;
use crate::error::{from_io, FleaError};
use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(crate) fn reverse(step: &Step) -> Result<Option<(ItemIdentity, ItemIdentity)>, FleaError> {
    let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
    Ok(
        match reverse_in(step, "", &mounts, &mut Freed::default())? {
            Reversed::Moved(old, new) => Some((old, new)),
            _ => None,
        },
    )
}

// What a reversed step leaves for the rest of the history.
pub(super) enum Reversed {
    Done,
    // The item's identity on either side of the move, for every record that names it.
    Moved(ItemIdentity, ItemIdentity),
    // The folder a link was taken from, for its redo, or why that redo is refused.
    Unlinked(Result<ItemIdentity, FleaError>),
}

// The mount table is the pass's own, read once for every step; op is the entry's, which tells a pasted image from New File.
// `freed` is the pass's own too: what a link gave up is there for the very next step and no later one.
pub(super) fn reverse_in(
    step: &Step,
    op: &str,
    mounts: &str,
    freed: &mut Freed,
) -> Result<Reversed, FleaError> {
    let name = freed.name.take();
    match step {
        // Back the way it came, and still refusing to clobber: something may occupy the old name now.
        // Only a RemovedEmptyDir step this entry recorded recreates a folder; a missing parent fails the rename and creates nothing.
        Step::Moved {
            from, to, after, ..
        } => {
            let current = ItemIdentity::inspect_in(to, mounts)?;
            if !after.same_item(&current) && !after.renumbered(&current, mounts) {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: to.to_string_lossy().into(),
                    msg: "the moved item was replaced, so undo left it in place".into(),
                });
            }
            rename_path(to, from)?;
            return Ok(if after.unchanged_for_move(&current) {
                Reversed::Moved(current, ItemIdentity::inspect_in(from, mounts)?)
            } else {
                Reversed::Done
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
        } => {
            let (dir, folder) = remove_link(path, identity, source, kind)?;
            freed.by_link(path, dir, &folder);
            return Ok(Reversed::Unlinked(undone_in(path, folder, mounts)));
        }
        // Newest first, and the first file that is not this copy's any more stops it, as a step each did.
        Step::Copied { .. } if super::list::is_list(step) => {
            let mut files = super::list::List::open(step)?.backwards();
            while let Some(file) = files.previous()? {
                if let Step::Copied { to, created, .. } = &file {
                    remove_copied(to, created, mounts)?;
                }
            }
        }
        Step::Copied {
            to,
            created,
            manifest,
            merge,
            ..
        } => {
            if let Some(handle) = manifest {
                // The manifest names only what the copy made, so the coarse whole-tree checks below are skipped.

                match crate::backend::copymanifest::remove_owned_in(handle, mounts) {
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
                        remove_copied(to, created, mounts)?
                    }
                }
            } else if *merge {
                return Err(crate::backend::mergeapply::merge_foreign_undo(to));
            } else {
                remove_copied(to, created, mounts)?;
            }
        }
        Step::MadeDir { path, identity } => {
            let current = ItemIdentity::inspect_in(path, mounts)?;
            // rmdir takes only an empty folder, so an equal date is proof enough where the number is made up.
            if !identity.same_item(&current) && !identity.renumbered(&current, mounts) {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: path.to_string_lossy().into(),
                    msg: "the new folder was replaced, so undo left it in place".into(),
                });
            }
            remove_empty(path)?;
        }
        Step::MadeFile { path, identity } => {
            remove_new_file(path, identity, op == PASTE_OP, mounts)?
        }
        Step::Trashed(entry) => freed.restore(name, entry)?,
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
    Ok(Reversed::Done)
}

// Today's whole-tree check, kept for successes and for a manifest that never verified a record.
fn remove_copied(to: &PathBuf, created: &ItemIdentity, mounts: &str) -> Result<(), FleaError> {
    let left = |path: &Path, what: &str| FleaError {
        where_: "undo".into(),
        path: path.display().to_string(),
        msg: format!("{what} changed since this operation, so undo left it in place"),
    };
    if !created.unchanged_for_move(&created.asked_in(to, mounts)?) {
        return Err(left(to, "the copied item"));
    }
    if !created.is_dir() {
        return leafclaim::remove(to, |there| created.unedited(there))
            .map(drop)
            .map_err(|refused| match refused {
                Refused::Replaced => left(to, "the copied item"),
                Refused::Io(e) => from_io("undo", &to.to_string_lossy(), &e),
                kept => FleaError {
                    where_: "undo".into(),
                    path: to.to_string_lossy().into_owned(),
                    msg: kept.to_string(),
                },
            });
    }
    let share = created.share(mounts);
    if share != Share::Other {
        // What the walk below notes is asked for again right before each item goes.
        stamps::begin();
        stamps::on(true, || share);
    }
    let newer = newer_inside(to, created.changed);
    let seen = stamps::take();
    let inside = "something inside the copied folder";
    if let Some(newer) = newer? {
        return Err(left(&newer, inside));
    }
    if seen.is_none() {
        return remove(to);
    }
    deep::remove_counting(to, false, &mut 0, seen.as_ref()).map_err(|e| match deep::is_changed(&e) {
        true => left(to, inside),
        false => from_io("undo", &to.display().to_string(), &e),
    })
}

fn remove_new_file(
    path: &Path,
    identity: &ItemIdentity,
    pasted: bool,
    mounts: &str,
) -> Result<(), FleaError> {
    let refuse = |msg: String| FleaError {
        where_: "undo".into(),
        path: path.to_string_lossy().into(),
        msg,
    };
    let changed = || refuse("the new file changed since creation, so undo left it in place".into());
    let now = match identity.share(mounts) {
        Share::Other => path
            .symlink_metadata()
            .map(|meta| ItemIdentity::record(&meta))
            .map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?,
        _ => identity.asked_in(path, mounts)?,
    };
    // New File reads its identity after creation, so a writer may already be in it: only an empty one goes.
    if !now.is_file() || (!pasted && now.len() != 0) || !identity.unchanged_for_move(&now)
    {
        return Err(changed());
    }
    let failed = |e: std::io::Error| from_io("undo", &path.to_string_lossy(), &e);
    if !pasted {
        return std::fs::remove_file(path).map_err(failed);
    }
    let removed = leafclaim::remove(path, |there| identity.unedited(there));
    removed.map(drop).map_err(|refused| match refused {
        Refused::Io(e) => failed(e),
        Refused::Replaced => changed(),
        kept => refuse(format!("the new file changed since creation: {kept}")),
    })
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
        stamps::note(&path, &meta);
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

// A link undo removes only the link made, never what was put at its name since, and it is judged again once claimed. The
// answer is the folder the claim was made in, held open.
fn remove_link(
    path: &Path,
    identity: &ItemIdentity,
    source: &Path,
    kind: &LinkKind,
) -> Result<(File, ItemIdentity), FleaError> {
    let shown = path.to_string_lossy();
    let refuse = |msg: String| FleaError {
        where_: "undo".into(),
        path: shown.to_string(),
        msg,
    };
    let left = |why: Unlike| {
        let what = if why == Unlike::Changed {
            "it"
        } else {
            "the last name"
        };
        refuse(format!("{}, so undo left {what} in place", why.why()))
    };
    let meta = path
        .symlink_metadata()
        .map_err(|e| from_io("undo", &shown, &e))?;
    link::judge(&ItemIdentity::record(&meta), identity, source, kind).map_err(left)?;
    link::take_back(path, identity, source, kind).map_err(|(refused, why)| match refused {
        Refused::Io(e) => from_io("undo", &shown, &e),
        Refused::Replaced => left(why),
        kept => refuse(format!("{}: {kept}", why.why())),
    })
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

#[cfg(test)]
#[path = "undofresh_tests.rs"]
mod fresh_tests;
