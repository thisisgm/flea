// One step put back, only while the item is still the one the step made or moved.
use super::leafclaim::{self, Refused};
use super::pair::Freed;
use super::{ItemIdentity, Step, PASTE_OP};
use crate::backend::copymanifest::{self, Outcome};
use crate::backend::link::{self, LinkKind, Unlike};
use crate::backend::redo::undone_in;
use crate::backend::renamecompat::rename_path_with_retry;
use crate::backend::statx::fresh::Share;
use crate::error::{from_io, FleaError};
use std::fs::File;
use std::path::{Path, PathBuf};

#[path = "undocopy.rs"]
mod copied;
use copied::remove_copied;
#[cfg(test)]
pub(crate) use copied::newer_inside;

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
            let same = after.same_item(&current);
            if !same && !after.renumbered(&current, mounts) {
                return Err(FleaError {
                    where_: "undo".into(),
                    path: to.to_string_lossy().into(),
                    msg: "the moved item was replaced, so undo left it in place".into(),
                });
            }
            let expected = if same { &current } else { after };
            let published = rename_path_with_retry(to, from, expected, &mut true)?.map(|landed| landed.item);
            if !after.unchanged_for_move(&current) {
                return Ok(Reversed::Done);
            }
            let now = ItemIdentity::inspect_in(from, mounts)?;
            return Ok(match current.put_back(published, now) {
                Some(now) => Reversed::Moved(current, now),
                None => Reversed::Done,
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
            let open = super::list::List::open_checked(step);
            let mut files = open.map_err(|failure| {
                freed.unsaved = failure.transient;
                freed.damaged_list = !failure.transient;
                failure.error
            })?.backwards();
            let (mut gone, mut end) = (0, files.place());
            loop {
                let file = match files.previous(files.count - gone) {
                    Ok(Some(file)) => file,
                    Ok(None) => break,
                    Err(failure) => {
                        freed.unsaved = failure.transient;
                        freed.damaged_list = !failure.transient;
                        if failure.transient && gone > 0 {
                            freed.rest = Some(files.remaining(step, end, gone));
                        }
                        return Err(failure.error);
                    }
                };
                if let Step::Copied { to, created, .. } = &file
                    && let Err(error) = remove_copied(to, created, mounts, freed, None)
                {
                    // A file's returned identity cannot replace the list's cursor.
                    freed.returned = None;
                    // The files that are still there stay in the list for the next try.
                    if freed.unsaved && gone > 0 {
                        freed.rest = Some(files.remaining(step, end, gone));
                    }
                    return Err(error);
                }
                (gone, end) = (gone + 1, files.place());
            }
        }
        Step::Copied {
            to,
            created,
            manifest,
            merge,
            ..
        } => {
            if *merge {
                match manifest.as_ref().map(|handle| copymanifest::remove_owned_in(handle, mounts, &mut freed.copies)) {
                    Some(Outcome::Done(report)) if report.kept.is_empty() => {}
                    Some(Outcome::Done(report)) => {
                        // What went is skipped by the next try, so the rest can still go then.
                        freed.unsaved = report.unsaved;
                        return Err(copymanifest::undo_err(to, copymanifest::summarize(&report)));
                    }
                    _ => return Err(crate::backend::mergeapply::merge_foreign_undo(to)),
                }
            } else {
                remove_copied(to, created, mounts, freed, manifest.as_ref())?;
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
            remove_new_file(path, identity, op == PASTE_OP, mounts, &mut freed.unsaved)?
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

fn remove_new_file(
    path: &Path,
    identity: &ItemIdentity,
    pasted: bool,
    mounts: &str,
    retry: &mut bool,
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
        _ => identity.asked_in(path, mounts, retry)?,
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
