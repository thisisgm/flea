// Copy Undo validates the landing before claiming it or removing any of its children.
use super::{Freed, ItemIdentity, Refused, Share, leafclaim};
use crate::backend::copyfile::deep;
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
    if created.is_unproven() {
        let why = if created.is_file() {
            "the copy could not be identified as the file this operation created, so undo left it in place"
        } else if created.is_dir() {
            "could not verify every item in the copied folder, so undo left it in place"
        } else {
            "the drive did not show where a copied link leads, so undo left the copy in place"
        };
        return Err(copymanifest::undo_err(to, why.into()));
    }
    let current = created.asked_in(to, mounts, &mut freed.unsaved)?;
    let manifest_root =
        manifest.is_some_and(|handle| !handle.complete()) && created.same_item(&current);
    if !manifest_root && !created.unchanged_for_move(&current) {
        return Err(left(to, "the copied item"));
    }
    let manifest = if created.is_dir() {
        Some(manifest.filter(|handle| handle.has_records()).ok_or_else(|| unread_records(to))?)
    } else {
        None
    };
    // Only its records tell a folder's own items from another program's where change times prove nothing.
    // A drive that stops answering here refuses like one that cannot tell.
    let times = !created.is_dir()
        || copymanifest::times_hold(to, to, &AtomicBool::new(false)).ok_or_else(|| unread_records(to))?;
    let share = created.share(mounts);
    let current = current
        .after_probe(to, share)
        .map_err(|e| from_io("undo", &to.to_string_lossy(), &e))?;
    let mut detail = None;
    let mut partial_done = false;
    if share != Share::Other {
        leafclaim::check_share_parent(to).map_err(|e| copymanifest::undo_err(to, e.to_string()))?;
    }
    let mut children = leafclaim::CopyClaims::default();
    let removed = freed
        .copies
        .remove_checked(to, to, &current, share != Share::Other, |at, claimed| {
            let Some(handle) = manifest else {
                std::fs::remove_file(at).map_err(Refused::Io)?;
                return Ok(true);
            };
            // A whole copy goes whole or not at all, so one edit keeps every item beside it.
            if handle.complete() {
                detail = copied_tree(at, to, created, handle.count(), share != Share::Other && !claimed);
                if detail.is_some() {
                    return Ok(false);
                }
                match copymanifest::check_owned(handle, at, share, times) {
                    Tree::Untouched => {}
                    Tree::Changed(rel) => {
                        detail = Some(changed_inside(&below(to, &rel)));
                        return Ok(false);
                    }
                    Tree::Unreadable => {
                        detail = Some(unread_records(to));
                        return Ok(false);
                    }
                }
            }
            match copymanifest::remove_owned_at(handle, at, mounts, (claimed, times), &mut children) {
                Outcome::Done(report) if report.kept.is_empty() => match at.symlink_metadata() {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
                    Err(e) => Err(Refused::Io(e)),
                    Ok(_) => {
                        partial_done = true;
                        Ok(false)
                    }
                },
                Outcome::Done(mut report) => {
                    freed.unsaved |= report.unsaved;
                    if let Some(kept) = report.retained.take() {
                        return Err(Refused::Kept(kept));
                    }
                    detail = Some(copymanifest::undo_err(to, copymanifest::summarize(&report)));
                    Ok(false)
                }
                Outcome::Fallback => {
                    detail = Some(unread_records(to));
                    Ok(false)
                }
            }
        });
    match removed {
        Ok(()) => Ok(()),
        Err(Refused::Returned(error, now)) => {
            freed.returned = Some(ItemIdentity::record(&now));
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

// The record count only bounds discovery. The creation records still have to match each item.
fn copied_tree(
    at: &Path, to: &Path, created: &ItemIdentity, most: usize, check_parents: bool,
) -> Option<FleaError> {
    match newest_inside(at, created.changed, most, check_parents) {
        Ok(Inside::Same) => None,
        Ok(Inside::Newer(newer)) => {
            let named = newer.strip_prefix(at).map_or_else(|_| to.to_path_buf(), |rel| to.join(rel));
            Some(changed_inside(&named))
        }
        Ok(Inside::Other) => Some(changed_inside(to)),
        Err(mut error) => {
            error.path = to.display().to_string();
            Some(error)
        }
    }
}

#[cfg(test)]
pub(crate) fn newer_inside(root: &Path, copied: (i64, i64), count: usize) -> Result<Option<PathBuf>, FleaError> {
    Ok(match newest_inside(root, copied, count, false)? {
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
fn newest_inside(
    root: &Path, copied: (i64, i64), most: usize, check_parents: bool,
) -> Result<Inside, FleaError> {
    let mut newer: Option<PathBuf> = None;
    let walk = deep::walk_exact(root, (most, &AtomicBool::new(false)), &mut |path, at, meta| {
        if check_parents && path != root {
            leafclaim::check_share_parent(at).map_err(|e| std::io::Error::other(e.to_string()))?;
        }
        if path != root
            && (meta.ctime(), meta.ctime_nsec()) > copied
            && newer.as_ref().is_none_or(|first| first.starts_with(path))
        {
            newer = Some(path.to_path_buf());
        }
        Ok(())
    });
    if let Some(newer) = newer {
        return Ok(Inside::Newer(newer));
    }
    let whole = walk.map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    Ok(if whole { Inside::Same } else { Inside::Other })
}
