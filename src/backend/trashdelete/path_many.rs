// Delete reviewed ordinary paths in bounded batches, each confirmed once per phase.
use super::PreparedPath;
use super::super::recovery::batch::{supports_syncfs, Batch};
use super::super::*;

fn is_storage_full(error: &Refusal) -> bool {
    // Match raw OS errno or io::ErrorKind text in detail(), never the user-facing shown() sentence.
    let detail = error.detail();
    let enospc = format!("(os error {})", libc::ENOSPC);
    let edquot = format!("(os error {})", libc::EDQUOT);
    if detail.contains(&enospc) || detail.contains(&edquot) {
        return true;
    }
    let lower = detail.to_ascii_lowercase();
    lower.contains("no space left on device")
        || lower.contains("storage full")
        || lower.contains("no storage space")
        || lower.contains("disk quota exceeded")
        || lower.contains("quota exceeded")
}

fn abandon_unbatched(held: PreparedPath) {
    FolderSyncs::without(|| held.abandon(Op::Delete, false));
}

pub fn delete_paths_many(
    items: &[&PathReview],
    recovery_root: &Path,
    cancel: &Cancellation,
) -> (Vec<Result<(), Refusal>>, bool) {
    // syncfs waits for everything unwritten on the disk, so while a big copy runs a few files are quicker one by one.
    if items.len() < RESTORE_BATCH_ITEMS {
        return delete_each(items, recovery_root, cancel);
    }
    delete_batches(items, recovery_root, cancel)
}

fn delete_each(
    items: &[&PathReview],
    recovery_root: &Path,
    cancel: &Cancellation,
) -> (Vec<Result<(), Refusal>>, bool) {
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        if cancel.check().is_err() {
            return (results, true);
        }
        results.push(FolderSyncs::without(|| item.delete(recovery_root)));
    }
    (results, false)
}

fn delete_batches(
    items: &[&PathReview],
    recovery_root: &Path,
    cancel: &Cancellation,
) -> (Vec<Result<(), Refusal>>, bool) {
    enum Slot {
        Batched(Box<PreparedPath>),
        Unbatched,
        Failed(Refusal),
    }
    enum State {
        Pending,
        Done(Result<(), Refusal>),
        Skipped,
    }

    let syncs = FolderSyncs::open();
    let mut results = Vec::with_capacity(items.len());
    let mut cancelled = false;
    let mut start = 0;

    while start < items.len() {
        let end = (start + RESTORE_BATCH_ITEMS).min(items.len());
        let mut batch = Batch::for_op(Op::Delete);
        let mut slots = Vec::with_capacity(end - start);
        let mut prepared_count = 0usize;

        for (local, item) in items[start..end].iter().enumerate() {
            if cancel.check().is_err() {
                cancelled = true;
                break;
            }
            if !item.parent_supports_syncfs() {
                slots.push(Slot::Unbatched);
                continue;
            }
            match item.prepare_delete(recovery_root, Some(batch.ticket(local))) {
                Ok(held) => {
                    if !supports_syncfs(&held.parent)
                        || !supports_syncfs(held.journal.record_file())
                    {
                        abandon_unbatched(held);
                        slots.push(Slot::Unbatched);
                    } else if let Err(error) = batch.include(&held.journal, &held.parent) {
                        abandon_unbatched(held);
                        slots.push(Slot::Failed(error.logged()));
                    } else {
                        prepared_count += 1;
                        slots.push(Slot::Batched(Box::new(held)));
                    }
                }
                Err(error) => {
                    // Flush already-prepared deletions first when disk space or inodes run out mid-batch.
                    if prepared_count > 0 && is_storage_full(&error) {
                        break;
                    }
                    slots.push(Slot::Failed(error.logged()));
                }
            }
        }

        let chunk_len = slots.len();
        let confirmation = if prepared_count > 0 {
            batch.prepare()
        } else {
            Ok(())
        };
        let mut states: Vec<_> = (0..chunk_len).map(|_| State::Pending).collect();

        for (local, slot) in slots.into_iter().enumerate() {
            let global = start + local;
            if cancelled || cancel.check().is_err() {
                cancelled = true;
                if let Slot::Batched(held) = slot {
                    if confirmation.is_ok() {
                        held.abandon(Op::Delete, true);
                    } else {
                        abandon_unbatched(*held);
                    }
                }
                states[local] = State::Skipped;
                continue;
            }
            let result = match slot {
                Slot::Failed(error) => Err(error),
                Slot::Unbatched => FolderSyncs::without(|| items[global].delete(recovery_root)),
                Slot::Batched(held) => match &confirmation {
                    Err(error) => {
                        abandon_unbatched(*held);
                        Err(error.clone().logged())
                    }
                    Ok(()) => items[global]
                        .delete_prepared(*held, || {})
                        .map_err(Refusal::logged),
                },
            };
            let failed = result.is_err();
            states[local] = State::Done(result);
            if failed && cancel.check().is_err() {
                cancelled = true;
            }
        }

        for (local, error) in batch.finish() {
            let error = error.logged();
            if let State::Done(result) = &mut states[local]
                && result.is_ok()
            {
                *result = Err(error);
            }
        }

        for state in states {
            match state {
                State::Done(result) => results.push(result),
                State::Skipped | State::Pending => break,
            }
        }
        start += chunk_len;
        if cancelled {
            break;
        }
    }

    drop(syncs);
    (results, cancelled)
}

#[cfg(test)]
#[path = "delete_batch_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "delete_full_disk_tests.rs"]
mod full_disk_tests;
