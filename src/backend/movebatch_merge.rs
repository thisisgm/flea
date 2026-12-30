// Batched cross-device regular-file moves for folder merges.
use super::stage::{
    confirm_run, finish_staged, is_remote_mount, rename_or_stage_at, StagedFile, StagedFinish,
};
use super::BATCH_ITEMS;
use crate::backend::copyfile::{force_exdev, At};
use crate::backend::durable::{self, Durability, DIR_UNCONFIRMED};
use crate::backend::mergeapply::{self, Counts, LandCtx};
use crate::backend::renamecompat::{case_twin_move, is_same_item_for_move};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

fn touch_pair(durability: &mut Durability, src: &Path, dst: At<'_>) {
    if dst.at != dst.named {
        if durability.durable
            && let Some(pinned_parent) = dst.at.parent()
            && durable::fsync_dir(pinned_parent).is_err()
            && let Some(named_parent) = dst.named.parent()
        {
            durability.touch(named_parent);
        }
    } else if let Some(parent) = dst.named.parent() {
        durability.touch(parent);
    }
    if let Some(parent) = src.parent() {
        durability.touch(parent);
    }
}

struct MergePending {
    staged: StagedFile,
    rel: String,
    kept: bool,
}

// One folder merge's cross-device regular-file batch and deferred empty-folder removals.
pub(crate) struct MergeBatch {
    pending: Vec<MergePending>,
    emptied: Vec<PathBuf>,
    // Remote or FUSE sources stay on move_any so each file avoids an extra source lstat RTT.
    source_remote: bool,
}

impl MergeBatch {
    pub(crate) fn new(src_dir: &Path) -> Self {
        let mounts = crate::backend::iomount::mountinfo().unwrap_or_default();
        let source_remote = is_remote_mount(src_dir, &mounts);
        Self { pending: Vec::new(), emptied: Vec::new(), source_remote }
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.source_remote
    }

    // Only single-link regular files stage into a batch; hard-linked siblings flush and use
    // land_one so unlinking one name never shifts another staged sibling's ctime before removal.
    pub(crate) fn can_stage(&self, meta: &std::fs::Metadata) -> bool {
        self.enabled() && meta.is_file() && meta.nlink() <= 1
    }

    // Stages one regular file moving inside a merge; same-fs renames answer immediately.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn land_file(
        &mut self,
        src: &Path,
        to: &Path,
        rel: String,
        kept: bool,
        meta: &std::fs::Metadata,
        land: &mut LandCtx<'_>,
        counts: &mut Counts,
    ) -> Result<(), FleaError> {
        let pinned_to = match crate::backend::opsreq::destdir::resolve_held_existing(to) {
            Ok(pinned) => pinned,
            Err(err) => {
                self.close(land.steps, land.ctx, counts);
                counts.failed.push(format!("{rel}: {}", err.to_write_error("move", to).msg));
                return Ok(());
            }
        };
        self.land_file_at(src, At { at: pinned_to.path(), named: to }, rel, kept, meta, land, counts)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn land_file_at(
        &mut self,
        src: &Path,
        to: At<'_>,
        rel: String,
        kept: bool,
        meta: &std::fs::Metadata,
        land: &mut LandCtx<'_>,
        counts: &mut Counts,
    ) -> Result<(), FleaError> {
        if self.pending.len() >= BATCH_ITEMS {
            self.close(land.steps, land.ctx, counts);
        }
        let source = ItemIdentity::record(meta);
        if is_same_item_for_move(src, to.at) {
            self.close(land.steps, land.ctx, counts);
            match case_twin_move(src, to.at) {
                Ok(()) => {
                    touch_pair(land.ctx, src, to);
                    record_moved(src, to, source, &rel, kept, land.steps, counts);
                }
                Err(e) => counts.failed.push(format!("{rel}: {}", e.msg)),
            }
            return Ok(());
        }
        let ctx = &mut *land.ctx;
        match rename_or_stage_at(
            src, to, source.clone(), force_exdev(), land.cancel, land.sink, Some(land.carried),
            || Ok(ctx),
        ) {
            Ok(None) => {
                touch_pair(land.ctx, src, to);
                record_moved(src, to, source, &rel, kept, land.steps, counts);
                Ok(())
            }
            Ok(Some(staged)) => {
                self.pending.push(MergePending { staged, rel, kept });
                Ok(())
            }
            Err(mut fail) => {
                let cancelled = land.cancel.load(Ordering::Relaxed)
                    || crate::backend::collide::cancelled(&fail.error.msg);
                if let Some(path) = fail.partial {
                    match fail.published.as_ref().and_then(|published| super::stage::copy_step(src, &path, &source, published)) {
                        Some(step) => land.steps.push(step),
                        None if crate::backend::collide::cancelled(&fail.error.msg) => {}
                        None => fail.error.msg = crate::backend::ops::unjournaled_partial(
                            &fail.error.msg, &path, "the destination could not be verified",
                        ),
                    }
                }
                self.close(land.steps, land.ctx, counts);
                if cancelled {
                    return Err(fail.error);
                }
                counts.failed.push(format!("{rel}: {}", fail.error.msg));
                Ok(())
            }
        }
    }

    // Removes an emptied source subfolder now if no files wait on confirm, or right after close.
    pub(crate) fn defer_emptied(&mut self, dir: PathBuf, steps: &mut Vec<Step>) {
        if self.pending.is_empty() {
            mergeapply::remove_emptied(&dir, steps);
        } else {
            self.emptied.push(dir);
        }
    }

    // Confirms staged copies, verifies and removes each source, then removes emptied folders.
    pub(crate) fn close(
        &mut self,
        steps: &mut Vec<Step>,
        durability: &mut Durability,
        counts: &mut Counts,
    ) {
        if !self.pending.is_empty() {
            let dsts: Vec<PathBuf> = self.pending.iter().map(|i| i.staged.dst.clone()).collect();
            if confirm_run(durability, &dsts).is_err() {
                for item in self.pending.drain(..) {
                    steps.extend(item.staged.copy_step());
                    counts.failed.push(format!("{}: {}", item.rel, DIR_UNCONFIRMED));
                }
            } else {
                for item in self.pending.drain(..) {
                    let s = item.staged;
                    let name = s.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match finish_staged(&s, &name, durability) {
                        StagedFinish::Moved => {
                            let step = undo::moved_with_identity(&s.src, &s.dst, s.source, s.published);
                            add_moved(step, item.kept, steps, counts);
                        }
                        StagedFinish::Changed(reason) | StagedFinish::Unverified(reason) => {
                            steps.extend(s.copy_step());
                            counts.failed.push(format!("{}: {reason}", item.rel));
                        }
                        StagedFinish::Gone(reason) => counts.failed.push(format!("{}: {reason}", item.rel)),
                        StagedFinish::Failed(crate::backend::copyfile::Unmoved { error, copy_to_undo, .. }) => {
                            if copy_to_undo {
                                steps.extend(s.copy_step());
                            }
                            counts.failed.push(format!("{}: {}", item.rel, error.msg));
                        }
                    }
                }
            }
        }
        for dir in self.emptied.drain(..) {
            mergeapply::remove_emptied(&dir, steps);
        }
    }
}

fn record_moved(
    src: &Path,
    to: At<'_>,
    source: ItemIdentity,
    rel: &str,
    kept: bool,
    steps: &mut Vec<Step>,
    counts: &mut Counts,
) {
    match ItemIdentity::inspect(to.at) {
        Ok(after) => add_moved(undo::moved_with_identity(src, to.named, source, after), kept, steps, counts),
        Err(e) => counts.failed.push(format!("{rel}: {}", e.msg)),
    }
}

fn add_moved(step: Step, kept: bool, steps: &mut Vec<Step>, counts: &mut Counts) {
    steps.push(step);
    counts.merged += 1;
    counts.kept_both += usize::from(kept);
}

#[cfg(test)]
#[path = "movebatch_merge_tests.rs"]
mod tests;
