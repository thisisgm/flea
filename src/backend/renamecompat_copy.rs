use super::{Source, KEPT, RENAME_UNCONFIRMED, STRANDED};
use crate::backend::copyfile::stamps::{self, Stamps};
use crate::backend::copyfile::{copy_any, sync, Progress};
use crate::backend::durable::Durability;
use crate::error::{from_io, FleaError};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[cfg(test)]
use super::FAIL_TAKE_BACK;

// The tests drive the copy fallback uncancelled through this name.
#[cfg(test)]
pub(crate) fn copy_then_remove(from: &Path, to: &Path) -> Result<(), FleaError> {
    copy_then_remove_with(from, to, &AtomicBool::new(false), Source::Item, &mut true)
}

// Exclusive copy creation refuses an existing destination and cleans up its own files on cancel.
pub(super) fn copy_then_remove_with(
    from: &Path,
    to: &Path,
    cancel: &AtomicBool,
    source: Source,
    retry_safe: &mut bool,
) -> Result<(), FleaError> {
    let mut sink = |_: u64, _: u64| {};
    // EXDEV and a GVFS WebDAV rename land here too, and a dav share is a durable destination.
    let mut durability = Durability::begin(to.parent().unwrap_or(from));
    let mut progress = Progress {
        cancel,
        on_bytes: &mut sink,
        partial: None,
        tree: None,
        manifest: None,
        durability: Some(&mut durability),
        for_move: source == Source::Item,
    };
    if let Err(error) = copy_any(from, to, &mut progress) {
        *retry_safe &= !progress.unverified_remnant();
        return Err(match progress.partial.as_deref() {
            Some(partial) if partial == to => rollback(to, rename_error(error), "the partial copy could not be removed", retry_safe),
            Some(_) => {
                *retry_safe = false;
                rename_error(error)
            }
            None => rename_error(error),
        });
    }
    drop(progress);
    let seen = stamps::take();
    // Roll back the landed copy if its containing directory could not be confirmed.
    if durability.flush_dirs().and_then(|()| settle(&mut durability, to, source)).is_err() {
        let msg = match take_back(to) {
            Ok(()) => RENAME_UNCONFIRMED.to_string(),
            Err(cleanup) => {
                *retry_safe = false;
                format!(
                    "{}; the new copy could not be removed: {}",
                    crate::backend::durable::DIR_UNCONFIRMED,
                    cleanup.msg,
                )
            }
        };
        return Err(FleaError {
            where_: "rename".to_string(),
            path: to.to_string_lossy().to_string(),
            msg,
        });
    }
    remove_source(from, to, source, seen.as_ref(), retry_safe)
}

// A stage is this job's own copy of an item still in place, so only an item's own bytes are worth the wait.
fn settle(durability: &mut Durability, to: &Path, source: Source) -> std::io::Result<()> {
    if source == Source::Stage || durability.durable {
        return Ok(());
    }
    sync::settle(Some(durability), &[to])
}

// A copy the destination does not show whole goes back, and the source stays.
pub(super) fn remove_source(
    from: &Path,
    to: &Path,
    source: Source,
    seen: Option<&Stamps>,
    retry_safe: &mut bool,
) -> Result<(), FleaError> {
    if let Err(e) = crate::backend::copyfile::landed::same_as_source(from, to) {
        return Err(undo_the_copy(to, e.error("rename", to), retry_safe));
    }
    if let Err(e) = seen.map_or(Ok(()), |seen| seen.unchanged(from)) {
        return Err(undo_the_copy(to, from_io("rename", &from.to_string_lossy(), &e), retry_safe));
    }
    use crate::backend::copyfile::Unremoved;
    match crate::backend::copyfile::remove_moved(from, seen) {
        Ok(()) => Ok(()),
        // The job owns the stage and can clear or report it. Its landed copy stays the result.
        Err(Unremoved::Whole(error) | Unremoved::Unsure(error) | Unremoved::Part(error))
            if source == Source::Stage =>
        {
            *retry_safe = false;
            Err(kept_error(from, error))
        }
        Err(unremoved) => Err(after_failed_removal(from, to, unremoved, retry_safe)),
    }
}

// Remove the duplicate if the source is intact. Keep the copy if any source data is gone.
pub(super) fn after_failed_removal(
    from: &Path,
    to: &Path,
    unremoved: crate::backend::copyfile::Unremoved,
    retry_safe: &mut bool,
) -> FleaError {
    use crate::backend::copyfile::Unremoved;
    match unremoved {
        Unremoved::Whole(error) => undo_the_copy(to, error, retry_safe),
        // The window words KEPT as partly removed. Here both names are whole, so it shows this message and reads the folder again.
        Unremoved::Unsure(error) => {
            *retry_safe = false;
            FleaError { where_: STRANDED.to_string(), ..kept_error(from, error) }
        }
        Unremoved::Part(error) => {
            *retry_safe = false;
            kept_error(from, error)
        }
    }
}

// A test can refuse rollback to exercise the leftover path for unconfirmed or partial copies.
fn take_back(to: &Path) -> Result<(), FleaError> {
    #[cfg(test)]
    if FAIL_TAKE_BACK.with(|fail| fail.replace(false)) {
        return Err(FleaError {
            where_: "rename".to_string(),
            path: to.to_string_lossy().to_string(),
            msg: "test refused the take-back".to_string(),
        });
    }
    remove_copy(to)
}

// The copy is this operation's own, so a folder its copied modes shut is opened to take it back.
fn remove_copy(to: &Path) -> Result<(), FleaError> {
    crate::backend::copyfile::deep::remove_deep(to, true)
        .map_err(|e| from_io("rename", &to.to_string_lossy(), &e))
}

// The target may hold the only complete copy, so keep it and report that outcome.
fn kept_error(from: &Path, error: FleaError) -> FleaError {
    FleaError {
        where_: KEPT.to_string(),
        path: from.to_string_lossy().to_string(),
        msg: error.msg,
    }
}

// Nothing of the source went, so the copy is a duplicate this operation takes back.
fn undo_the_copy(to: &Path, error: FleaError, retry_safe: &mut bool) -> FleaError {
    rollback(to, rename_error(error), "the copy left behind could not be removed", retry_safe)
}

fn rollback(to: &Path, mut error: FleaError, reason: &str, retry_safe: &mut bool) -> FleaError {
    if let Err(cleanup) = take_back(to) {
        *retry_safe = false;
        error.path = to.to_string_lossy().to_string();
        error.msg = format!("{}; {reason}: {}", error.msg, cleanup.msg);
    }
    error
}

fn rename_error(mut error: FleaError) -> FleaError {
    error.where_ = "rename".to_string();
    error
}
