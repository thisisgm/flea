// Copy Undo validates the landing before claiming it or removing any of its children.
use super::{Freed, ItemIdentity, Refused, Share};
use crate::backend::copyfile::{deep, stamps};
use crate::backend::copymanifest::{self, Handle, Outcome};
use crate::error::{FleaError, from_io};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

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
    let current = created.asked_in(to, mounts)?;
    let manifest_root =
        manifest.is_some_and(|handle| !handle.complete()) && created.same_item(&current);
    if !manifest_root && !created.unchanged_for_move(&current) {
        return Err(left(to, "the copied item"));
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
            if manifest.is_none_or(|handle| handle.complete() && !handle.requires_records()) {
                (seen, detail) = copied_tree(at, to, created, share);
                if detail.is_some() {
                    return Ok(false);
                }
            }

            if let Some(handle) = manifest {
                match copymanifest::remove_owned_at(handle, at, mounts, (claimed, false), &mut children) {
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
                    Outcome::Fallback if handle.requires_records() => {
                        detail = Some(copymanifest::undo_err(to, "the record of this copied folder could not be read".into()));
                        return Ok(false);
                    }
                    Outcome::Fallback if !created.unchanged_for_move(&current) => return Ok(false),
                    Outcome::Fallback if seen.is_none() => {
                        (seen, detail) = copied_tree(at, to, created, share);
                        if detail.is_some() {
                            return Ok(false);
                        }
                    }
                    Outcome::Fallback => {}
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
        Err(kept) => Err(FleaError {
            where_: "undo".into(),
            path: to.display().to_string(),
            msg: kept.to_string(),
        }),
    }
}

fn copied_tree(
    at: &Path,
    to: &Path,
    created: &ItemIdentity,
    share: Share,
) -> (Option<stamps::Stamps>, Option<FleaError>) {
    stamps::begin();
    stamps::on(true, || share);
    let checked = newer_inside(at, created.changed);
    let seen = stamps::take();
    let error = match checked {
        Ok(None) => None,
        Ok(Some(newer)) => {
            let named = newer
                .strip_prefix(at)
                .map_or_else(|_| to.to_path_buf(), |rel| to.join(rel));
            Some(FleaError {
                where_: "undo".into(),
                path: named.to_string_lossy().into_owned(),
                msg: "something inside the copied folder changed since this operation, so undo left it in place".into(),
            })
        }
        Err(mut error) => {
            error.path = to.display().to_string();
            Some(error)
        }
    };
    (seen, error)
}

// Issue 111: a directory keeps its own ctime while a file inside it is edited, and the copy sets the root mode last, so the root identity alone cannot prove the tree untouched.
pub(crate) fn newer_inside(
    root: &std::path::Path,
    copied: (i64, i64),
) -> Result<Option<PathBuf>, FleaError> {
    let mut newer: Option<PathBuf> = None;
    let walk = deep::walk(root, &mut |path, _, meta| {
        if path != root
            && (meta.ctime(), meta.ctime_nsec()) > copied
            && newer.as_ref().is_none_or(|first| first.starts_with(path))
        {
            newer = Some(path.to_path_buf());
        }
        stamps::note(path, meta);
        Ok(())
    });
    if newer.is_some() {
        return Ok(newer);
    }
    walk.map_err(|e| from_io("undo", &root.to_string_lossy(), &e))?;
    Ok(None)
}
