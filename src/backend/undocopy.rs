// Copy Undo validates the landing before claiming it or removing any of its children.
use super::{Freed, ItemIdentity, Refused, Share};
use crate::backend::copyfile::{deep, stamps};
use crate::backend::copymanifest::{self, Handle, Outcome, Tree};
use crate::error::{FleaError, from_io};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

// A whole tree is isolated from its public name before checking or walking its children.
pub(super) fn remove_copied(
    to: &Path,
    created: &ItemIdentity,
    mounts: &str,
    freed: &mut Freed,
    manifest: Option<&Handle>,
) -> Result<(), FleaError> {
    let left = |path: &Path, what: &str| FleaError {
        where_: "undo".into(),
        path: path.display().to_string(),
        msg: format!("{what} changed since this operation, so undo left it in place"),
    };
    // The size cap on saved records takes the oldest, and the whole-tree check stands in for those where it can. It cannot for
    // a copy that stopped partway, since only the records tell which of the items there are the copy's.
    // The number of items a finished copy made outlives its records, and without either nothing tells an added item from a copied one.
    let entries = manifest.filter(|handle| handle.complete()).map(Handle::count);
    let manifest = manifest.filter(|handle| !(handle.complete() && handle.gone()));
    let current = created.asked_in(to, mounts)?;
    if created.is_unproven() {
        return Err(copymanifest::undo_err(to, "the drive did not show where a copied link leads, so undo left the copy in place".into()));
    }
    let manifest_root =
        manifest.is_some_and(|handle| !handle.complete()) && created.same_item(&current);
    if !manifest_root && !created.unchanged_for_move(&current) {
        return Err(left(to, "the copied item"));
    }
    // Only its records tell a folder's own items from another program's where change times prove nothing.
    // A drive that stops answering here refuses like one that cannot tell.
    let times = !created.is_dir()
        || copymanifest::times_hold(to, to, &AtomicBool::new(false)).ok_or_else(|| unread_records(to))?;
    if manifest.is_none() && (!times || created.is_dir() && entries.is_none()) {
        return Err(unread_records(to));
    }
    let share = created.share(mounts);
    let current = current
        .after_probe(to, share)
        .map_err(|e| from_io("undo", &to.to_string_lossy(), &e))?;
    let mut detail = None;
    let mut partial_done = false;
    let mut children = super::leafclaim::CopyClaims::default();
    let removed = freed
        .copies
        .remove(to, &current, share != Share::Other, |at, claimed| {
            if !created.is_dir() {
                std::fs::remove_file(at)?;
                return Ok(true);
            }
            let mut seen = None;
            // A whole copy goes whole or not at all, so one edit keeps every item beside it.
            if manifest.is_none_or(Handle::complete) {
                // An sshfs look can leave a second name for a moment, so there the records alone say what belongs to the copy.
                let most = entries.filter(|_| share == Share::Other || manifest.is_none()).unwrap_or(usize::MAX);
                (seen, detail) = copied_tree(at, to, created, share, most);
                if detail.is_some() {
                    return Ok(false);
                }
                match manifest.map(|handle| copymanifest::check_owned(handle, at, share, times)) {
                    None | Some(Tree::Untouched) => {}
                    Some(Tree::Changed(rel)) => {
                        detail = Some(changed_inside(&below(to, &rel)));
                        return Ok(false);
                    }
                    Some(Tree::Unreadable) => {
                        detail = Some(unread_records(to));
                        return Ok(false);
                    }
                }
            }

            if let Some(handle) = manifest {
                match copymanifest::remove_owned_at(handle, at, mounts, (claimed, false, times), &mut children) {
                    Outcome::Done(report) if report.kept.is_empty() => {
                        return match at.symlink_metadata() {
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
                            Err(e) => Err(e),
                            Ok(_) => {
                                partial_done = true;
                                Ok(false)
                            }
                        };
                    }
                    Outcome::Done(report) => {
                        detail = Some(copymanifest::undo_err(to, copymanifest::summarize(&report)));
                        return Ok(false);
                    }
                    // Records that cannot be read say nothing about what else is in the folder, so it is never removed whole.
                    Outcome::Fallback => {
                        detail = Some(unread_records(to));
                        return Ok(false);
                    }
                }
            }
            deep::remove_counting(at, false, &mut 0, seen.as_ref()).map(|()| true)
        });
    match removed {
        Ok(()) => Ok(()),
        Err(Refused::Returned(error, now)) => {
            freed.returned = Some(*now);
            Err(from_io("undo", &to.to_string_lossy(), &error))
        }
        Err(Refused::Replaced) if partial_done => Ok(()),
        Err(Refused::Replaced) => Err(detail.unwrap_or_else(|| left(to, "the copied item"))),
        Err(Refused::Io(error)) if deep::is_changed(&error) => {
            Err(left(to, "something inside the copied folder"))
        }
        Err(Refused::Io(error)) => Err(from_io("undo", &to.to_string_lossy(), &error)),
        Err(unsaved @ Refused::Unsaved(_)) => {
            freed.unsaved = true;
            Err(FleaError {
                where_: "undo".into(),
                path: to.display().to_string(),
                msg: unsaved.to_string(),
            })
        }
        Err(kept) => Err(FleaError {
            where_: "undo".into(),
            path: to.display().to_string(),
            msg: kept.to_string(),
        }),
    }
}

fn unread_records(to: &Path) -> FleaError {
    copymanifest::undo_err(to, "the record of this copied folder could not be read".into())
}

// Joining an empty path would add a slash to the folder's own name.
fn below(to: &Path, rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rel) }
}

fn changed_inside(path: &Path) -> FleaError {
    FleaError {
        where_: "undo".into(),
        path: path.display().to_string(),
        msg: "something inside the copied folder changed since this operation, so undo left it in place".into(),
    }
}

// The stamps of every item, and what keeps the tree: an item newer than the copy, or one more or less than the `most` it made.
fn copied_tree(
    at: &Path,
    to: &Path,
    created: &ItemIdentity,
    share: Share,
    most: usize,
) -> (Option<stamps::Stamps>, Option<FleaError>) {
    stamps::begin();
    stamps::on(true, || share);
    let checked = newest_inside(at, created.changed, most);
    let seen = stamps::take();
    let error = match checked {
        Ok(Inside::Same) => None,
        Ok(Inside::Newer(newer)) => {
            let named = newer
                .strip_prefix(at)
                .map_or_else(|_| to.to_path_buf(), |rel| to.join(rel));
            Some(changed_inside(&named))
        }
        Ok(Inside::Other) => Some(changed_inside(to)),
        Err(mut error) => {
            error.path = to.display().to_string();
            Some(error)
        }
    };
    (seen, error)
}

#[cfg(test)]
pub(crate) fn newer_inside(root: &Path, copied: (i64, i64)) -> Result<Option<PathBuf>, FleaError> {
    Ok(match newest_inside(root, copied, usize::MAX)? {
        Inside::Newer(path) => Some(path),
        _ => None,
    })
}

enum Inside {
    Same,
    Newer(PathBuf),
    // More or fewer items than the copy made.
    Other,
}

// Issue 111: a directory keeps its own ctime while a file inside it is edited, and the copy sets the root mode last, so the root identity alone cannot prove the tree untouched.
fn newest_inside(root: &Path, copied: (i64, i64), most: usize) -> Result<Inside, FleaError> {
    let mut newer: Option<PathBuf> = None;
    let walk = deep::walk_exact(root, (most, &AtomicBool::new(false)), &mut |path, _, meta| {
        if path != root
            && (meta.ctime(), meta.ctime_nsec()) > copied
            && newer.as_ref().is_none_or(|first| first.starts_with(path))
        {
            newer = Some(path.to_path_buf());
        }
        stamps::note(path, meta);
        Ok(())
    });
    if let Some(newer) = newer {
        return Ok(Inside::Newer(newer));
    }
    let whole = walk.map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    Ok(if whole || most == usize::MAX { Inside::Same } else { Inside::Other })
}
