use super::{Landed, Source, KEPT, RENAME_UNCONFIRMED, STRANDED};
use crate::backend::copyfile::stamps::{self, Stamps};
use crate::backend::copyfile::{all_shown, copy_any, sync, take_back_copy, Made, Progress};
use crate::backend::copymanifest::{finish_complete, times_hold};
use crate::backend::undo::ItemIdentity;
use crate::backend::durable::Durability;
use crate::error::{from_io, FleaError};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[cfg(test)]
use super::FAIL_TAKE_BACK;

// The tests drive the copy fallback uncancelled through this name.
#[cfg(test)]
pub(crate) fn copy_then_remove(from: &Path, to: &Path) -> Result<(), FleaError> {
    copy_then_remove_with(from, to, &AtomicBool::new(false), (Source::Item, None), &mut true).map(|_| ())
}

// Exclusive copy creation refuses an existing destination and cleans up its own files on cancel. The answer is the copy as it
// was published. A copy that did not read the item in `expected` goes back, and what it read stays.
pub(super) fn copy_then_remove_with(
    from: &Path,
    to: &Path,
    cancel: &AtomicBool,
    (source, expected): (Source, Option<&ItemIdentity>),
    retry_safe: &mut bool,
) -> Result<Option<Landed>, FleaError> {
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
        copied_entries: 0,
    };
    if let Err(error) = copy_any(from, to, &mut progress) {
        let unverified = progress.unverified_remnant();
        *retry_safe &= !unverified;
        let landed = progress.durability.as_deref_mut().and_then(|durability| durability.landed.take());
        return Err(match progress.partial.take().as_deref() {
            // It holds an item that can be another program's, so none of it goes.
            Some(partial) if unverified => {
                let mut error = rename_error(error);
                error.msg.push_str(&format!("; the partial copy was left as {}", flea::bytename::path_text(partial)));
                error
            }
            Some(partial) if partial == to => rollback(to, (landed.as_ref(), progress.made()), rename_error(error), "the partial copy could not be removed", retry_safe),
            Some(_) => {
                *retry_safe = false;
                rename_error(error)
            }
            None => rename_error(error),
        });
    }
    let seen = stamps::take();
    if let Err(error) = all_shown(&progress, to) {
        *retry_safe = false;
        return Err(rename_error(error));
    }
    let read = seen.as_ref().and_then(|seen| seen.root.as_ref());
    if let Some(expected) = expected && !read.is_some_and(|read| expected.read_as(read)) {
        let landed = progress.durability.as_deref_mut().and_then(|durability| durability.landed.take());
        let replaced = FleaError {
            where_: "undo".into(),
            path: flea::bytename::path_text(from).into_owned(),
            msg: "the moved item was replaced, so undo left it in place".into(),
        };
        return Err(rollback(to, (landed.as_ref(), progress.made()), replaced, LEFT_BEHIND, retry_safe));
    }
    // Roll back the landed copy if its containing directory could not be confirmed.
    if progress.durability.as_deref_mut().is_some_and(|durability| durability.flush_dirs().and_then(|()| settle(durability, to, source)).is_err()) {
        let published = progress.durability.as_deref_mut().and_then(|durability| durability.landed.take());
        let msg = match take_back(to, (published.as_ref(), progress.made())) {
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
    let mut published = progress.durability.as_deref_mut().and_then(|durability| durability.landed.take());
    if source == Source::Item && let Err(error) = crate::backend::copyfile::verify_copied_tree(&mut progress, to, &mut published) {
        *retry_safe = false;
        return Err(rename_error(error));
    }
    // Asked while the source is there. A folder edited since it landed is not the copy that an older step made.
    let folder = progress.copied_entries > 0;
    let untouched = folder && seen.as_ref().is_some_and(Stamps::newest_root) && times_hold(from, from, cancel) == Some(true);
    remove_source(from, to, source, seen.as_ref(), (published.as_ref(), progress.made()), retry_safe)?;
    let entries = if untouched { progress.copied_entries } else { 0 };
    let records = finish_complete(progress.manifest.take().filter(|_| untouched), to, entries);
    Ok(published.map(|item| Landed { item, records }))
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
    (published, made): (Option<&ItemIdentity>, Made<'_>),
    retry_safe: &mut bool,
) -> Result<(), FleaError> {
    use crate::backend::copyfile::landed::{self, Unlanded};
    let landed = landed::same_as_source(from, to);
    if !landed.as_ref().is_ok_and(|meta| {
        published.is_some_and(|was| was.unchanged_for_move(&ItemIdentity::record(meta)))
    }) {
        let error = landed.err().unwrap_or(Unlanded::Short).error("rename", to);
        return Err(undo_the_copy(to, (published, made), error, retry_safe));
    }
    if let Err(e) = seen.map_or(Ok(()), |seen| seen.unchanged(from, &AtomicBool::new(false))) {
        return Err(undo_the_copy(to, (published, made), from_io("rename", &from.to_string_lossy(), &e), retry_safe));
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
        Err(unremoved) => Err(after_failed_removal(from, to, (published, made), unremoved, retry_safe)),
    }
}

// Remove the duplicate if the source is intact. Keep the copy if any source data is gone.
pub(super) fn after_failed_removal(
    from: &Path,
    to: &Path,
    ours: (Option<&ItemIdentity>, Made<'_>),
    unremoved: crate::backend::copyfile::Unremoved,
    retry_safe: &mut bool,
) -> FleaError {
    use crate::backend::copyfile::Unremoved;
    match unremoved {
        Unremoved::Whole(error) => undo_the_copy(to, ours, error, retry_safe),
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
fn take_back(to: &Path, (published, made): (Option<&ItemIdentity>, Made<'_>)) -> Result<(), FleaError> {
    #[cfg(test)]
    if FAIL_TAKE_BACK.with(|fail| fail.replace(false)) {
        return Err(FleaError {
            where_: "rename".to_string(),
            path: to.to_string_lossy().to_string(),
            msg: "test refused the take-back".to_string(),
        });
    }
    let path = to.to_string_lossy().into_owned();
    let error = |msg| FleaError { where_: "rename".into(), path: path.clone(), msg };
    let Some(published) = published else {
        return Err(error("the destination could not be verified".into()));
    };
    take_back_copy(to, published, made).map_err(|refused| error(refused.to_string()))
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
fn undo_the_copy(to: &Path, ours: (Option<&ItemIdentity>, Made<'_>), error: FleaError, retry_safe: &mut bool) -> FleaError {
    rollback(to, ours, rename_error(error), LEFT_BEHIND, retry_safe)
}

const LEFT_BEHIND: &str = "the copy left behind could not be removed";

fn rollback(to: &Path, ours: (Option<&ItemIdentity>, Made<'_>), mut error: FleaError, reason: &str, retry_safe: &mut bool) -> FleaError {
    if let Err(cleanup) = take_back(to, ours) {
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
