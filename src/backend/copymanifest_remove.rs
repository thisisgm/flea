// Undo only the names and identities recorded by the copy.
use super::{Decoded, Handle, Kept, Outcome, Report, decode};
use crate::backend::statx::fresh::{Share, left_by};
use crate::backend::undo::ItemIdentity;
use std::path::{Component, Path, PathBuf};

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
    remove_owned_in(handle, "")
}

pub fn remove_owned_in(handle: &Handle, mounts: &str) -> Outcome {
    remove_owned_at(handle, &handle.root, mounts, false)
}

pub(crate) fn remove_owned_at(
    handle: &Handle,
    root: &Path,
    mounts: &str,
    claimed: bool,
) -> Outcome {
    let mut report = Report {
        total: handle.count,
        removed: 0,
        kept: Vec::new(),
    };
    let mut offset = handle.records.end();
    let mut processed = 0usize;
    loop {
        let bytes = match handle.records.previous(&mut offset) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => return unfinished(handle, report, processed),
        };
        processed += 1;
        let Some(record) = decode(&bytes) else {
            return unfinished(handle, report, processed - 1);
        };
        remove_one(handle, root, &record, mounts, claimed, &mut report);
        if report.kept.first().is_some_and(|kept| kept.reason == LEFT) {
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

// The next look would leave one more, so undo stops at the first one and names it before anything else it kept.
const LEFT: &str = "undo stopped, because this second name of a copied file may still be there";

fn remove_one(
    handle: &Handle,
    root: &Path,
    record: &Decoded,
    mounts: &str,
    claimed: bool,
    report: &mut Report,
) {
    use crate::backend::copyfile::{held_path, open_dir};
    use crate::backend::undo::leafclaim::{CopyClaims, Refused};

    let shown = handle.root.join(&record.rel);
    let Some(mut abs) = contained(root, &record.rel) else {
        return report.kept.push(Kept {
            path: shown,
            reason: "it was replaced after the copy",
        });
    };
    // Pin each parent without following symlinks before touching the leaf.
    let mut parent = None;
    if let Some(leaf) = record.rel.file_name() {
        let held = (|| {
            let mut dir = open_dir(root)?;
            for component in record.rel.parent().into_iter().flat_map(Path::components) {
                dir = open_dir(&held_path(&dir).join(component))?;
            }
            Ok::<_, std::io::Error>(dir)
        })();
        match held {
            Ok(dir) => {
                abs = held_path(&dir).join(leaf);
                parent = Some(dir);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {
                return report.kept.push(Kept {
                    path: shown,
                    reason: "it was replaced after the copy",
                });
            }
        }
    }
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
    let was = ItemIdentity::from_parts(
        record.dev,
        record.ino,
        record.kind,
        record.len,
        record.mtime,
        (0, 0),
        None,
    );
    let now = ItemIdentity::looked(&meta, ino);
    if !was.same_item(&now) {
        return report.kept.push(Kept {
            path: shown,
            reason: "it was replaced after the copy",
        });
    }
    if !meta.is_dir() && !was.unedited(&now) {
        return report.kept.push(Kept {
            path: shown,
            reason: "it was modified after the copy",
        });
    }
    let removed = if meta.is_dir() {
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
                CopyClaims::default().remove(
                    &abs,
                    &current,
                    claimed || share == Share::Sshfs,
                    |path, _| std::fs::remove_file(path).map(|()| true),
                )
            })
    };
    drop(parent);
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
        Err(Refused::Kept(kept)) => report.kept.push(Kept {
            path: kept.0.unwrap_or(shown),
            reason: "it could not be returned",
        }),
        Err(_) => report.kept.push(Kept {
            path: shown,
            reason: "it could not be removed",
        }),
    }
}
