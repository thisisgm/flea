// Undo only the names and identities recorded by the copy.
use super::verify::{drive_type, own_times};
use super::{Decoded, Handle, Kept, Outcome, Report, decode};
use crate::backend::fsinfo::folder_magic;
use crate::backend::statx::fresh::{Share, left_by};
use crate::backend::undo::ItemIdentity;
use crate::backend::undo::leafclaim::{CopyClaims, Refused, check_share_parent};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

// A manifest path is always under its root; anything else is kept, never followed.
pub(super) fn contained(root: &Path, rel: &Path) -> Option<PathBuf> {
    if rel.is_absolute() || rel.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    let abs = root.join(rel);
    if abs.starts_with(root) {
        Some(abs)
    } else {
        None
    }
}

// Reverse creation order is deepest first; Records::previous streams that way without holding the manifest whole.
#[cfg(test)]
pub fn remove_owned(handle: &Handle) -> Outcome {
    remove_owned_in(handle, "", &mut CopyClaims::default())
}

pub(crate) fn remove_owned_in(handle: &Handle, mounts: &str, copies: &mut CopyClaims) -> Outcome {
    let root = handle.root.clone();
    // Settled before the first item goes. A folder that is gone has no drive to ask, and what is left of the copy is judged
    // by its change times too. Any other failure leaves the type unknown, so nothing is removed.
    let times = match drive_type(&handle.root, &AtomicBool::new(false), move || folder_magic(&root)) {
        Ok(Ok(magic)) => magic.is_none_or(|magic| !own_times(magic)),
        _ => return Outcome::Fallback,
    };
    remove_owned_at(handle, &handle.root, mounts, (false, times), copies)
}

pub(crate) fn remove_owned_at(
    handle: &Handle,
    root: &Path,
    mounts: &str,
    (claimed, times): (bool, bool),
    copies: &mut CopyClaims,
) -> Outcome {
    let mut report = Report {
        total: handle.count,
        removed: 0,
        kept: Vec::new(),
        unsaved: false,
        retained: None,
    };
    let Ok(Some(records)) = handle.records() else { return Outcome::Fallback };
    let mut offset = records.end();
    let mut processed = 0usize;
    loop {
        let bytes = match records.previous(&mut offset) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => return unfinished(handle, report, processed),
        };
        processed += 1;
        let Some(record) = decode(&bytes) else {
            return unfinished(handle, report, processed - 1);
        };
        remove_one(handle, root, &record, mounts, (claimed, times), copies, &mut report);
        if report.unsaved || report.retained.is_some() || report.kept.first().is_some_and(|kept| kept.reason == LEFT) {
            break;
        }
    }
    Outcome::Done(report)
}

// A damaged stream after verified deletions never widens into a whole-tree removal.
pub(super) fn unfinished(handle: &Handle, mut report: Report, processed: usize) -> Outcome {
    if processed == 0 {
        return Outcome::Fallback;
    }
    report.kept.push(Kept {
        path: handle.root.clone(),
        reason: "the record of this copy could not be read",
    });
    Outcome::Done(report)
}

// Pin each parent without following symlinks before touching a leaf, including on deep trees.
pub(super) fn held_entry(root: &Path, rel: &Path) -> std::io::Result<(PathBuf, Option<std::fs::File>)> {
    use crate::backend::copyfile::held_path;
    use std::os::unix::fs::OpenOptionsExt;
    let open_dir = |at: &Path| std::fs::OpenOptions::new().read(true)
        .custom_flags(crate::oflags::O_DIRECTORY | crate::oflags::O_NOFOLLOW | crate::oflags::O_PATH)
        .open(at);
    let abs = contained(root, rel).ok_or(std::io::ErrorKind::InvalidData)?;
    let Some(leaf) = rel.file_name() else { return Ok((abs, None)) };
    let mut dir = open_dir(root)?;
    for component in rel.parent().into_iter().flat_map(Path::components) {
        dir = open_dir(&held_path(&dir).join(component))?;
    }
    Ok((held_path(&dir).join(leaf), Some(dir)))
}

// The next look would leave one more, so undo stops at the first one and names it before anything else it kept.
const LEFT: &str = "undo stopped, because this second name of a copied file may still be there";

pub(super) fn remove_one(
    handle: &Handle,
    root: &Path,
    record: &Decoded,
    mounts: &str,
    (claimed, times): (bool, bool),
    copies: &mut CopyClaims,
    report: &mut Report,
) {
    let shown = handle.root.join(&record.rel);
    let (abs, _parent) = match held_entry(root, &record.rel) {
        Ok(held) => held,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => return report.kept.push(Kept {
            path: shown,
            reason: "it was replaced after the copy",
        }),
    };
    let share = Share::on(record.dev, mounts);
    // Share probes need the known public spelling when no root was claimed.
    let lookup = if share == Share::Other || claimed {
        &abs
    } else {
        &shown
    };
    let (meta, ino) = match share.look(lookup, record.kind == libc::S_IFDIR) {
        Ok(looked) => looked,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            return match left_by(&e) {
                Some(second) => report.kept.insert(
                    0,
                    Kept {
                        path: second,
                        reason: LEFT,
                    },
                ),
                None => report.kept.push(Kept {
                    path: shown,
                    reason: "it could not be removed",
                }),
            };
        }
    };
    let was = record.identity();
    let now = ItemIdentity::looked(&meta, ino);
    if !was.same_item(&now) {
        return report.kept.push(Kept {
            path: shown,
            reason: "it was replaced after the copy",
        });
    }
    if !record.untouched(&now, times) {
        return report.kept.push(Kept {
            path: shown,
            reason: "it was modified after the copy",
        });
    }
    let removed = if share != Share::Other && !claimed && let Err(error) = check_share_parent(&abs) {
        Err(error)
    } else if meta.is_dir() {
        copies.forget_below(&shown);
        abs.symlink_metadata()
            .map(|m| ItemIdentity::record(&m))
            .and_then(|current| {
                if now.same_item(&current) || share != Share::Other && now.same_content(&current) {
                    std::fs::remove_dir(&abs)
                } else {
                    Err(crate::backend::copyfile::deep::changed_since())
                }
            })
            .map_err(Refused::Io)
    } else {
        now.after_probe(&abs, share)
            .map_err(Refused::Io)
            .and_then(|current| {
                copies.remove_from(
                    &abs,
                    &shown,
                    &current,
                    claimed || share != Share::Other,
                    |path, _| {
                        if !record.content_matches(path, &current, times, &AtomicBool::new(false)) {
                            return Err(crate::backend::copyfile::deep::changed_since());
                        }
                        std::fs::remove_file(path).map(|()| true)
                    },
                )
            })
    };
    match removed {
        Ok(()) => report.removed += 1,
        Err(Refused::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(Refused::Io(e)) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
            report.kept.push(Kept {
                path: shown,
                reason: "it is not empty",
            })
        }
        Err(Refused::Replaced) => report.kept.push(Kept {
            path: shown,
            reason: "it was replaced after the copy",
        }),
        Err(Refused::Unsaved(error)) => {
            eprintln!("flea: {}", crate::error::io_message(&error));
            report.unsaved = true;
            report.kept.push(Kept {
                path: shown,
                reason: "its recovery record could not be saved",
            });
        }
        Err(Refused::Kept(kept)) => {
            report.kept.push(Kept {
                path: (kept.0).0.clone().unwrap_or(shown),
                reason: "it could not be returned",
            });
            report.retained = Some(kept);
        }
        Err(_) => report.kept.push(Kept {
            path: shown,
            reason: NOT_REMOVED,
        }),
    }
}

pub(super) const NOT_REMOVED: &str = "it could not be removed";
