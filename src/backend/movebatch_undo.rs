// Batched cross-device regular-file moves for undo passes.
use super::stage::{
    confirm_run, finish_staged, is_remote_mount, rename_or_stage, StagedFile, StagedFinish,
};
use super::{force_copy, BATCH_ITEMS};
use crate::backend::copyfile::{take_back_copy, Made};
use crate::backend::copymanifest::Handle;
use crate::backend::durable::{Durability, DIR_UNCONFIRMED};
use crate::backend::renamecompat::{is_same_item_for_move, rename_path_with_retry, RENAME_UNCONFIRMED};
use crate::backend::undo::ItemIdentity;
use crate::error::FleaError;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const S_IFREG: u32 = 0o100000;

struct UndoPending {
    staged: StagedFile,
    rebase: bool,
    at: usize,
}

// One undo pass's cross-device regular-file batch, caching Durability per target device.
pub(crate) struct UndoBatch {
    pending: Vec<UndoPending>,
    // Cached target parent path and st_dev so same-folder remote targets avoid per-file stat RTTs.
    durability: Option<(PathBuf, Option<u64>, Durability)>,
    // Cached per source st_dev so FUSE/network sources stay on rename_path without per-file checks.
    source_remote: Option<(u64, bool)>,
    // The step in hand, by its place in the entry, and the steps that are done.
    pub(crate) at: usize,
    pub(crate) landed: Vec<usize>,
    pub(crate) retry_safe: bool,
    // The folders that a copy from another drive put back, with the records of what is in them now.
    pub(crate) fresh: Vec<(ItemIdentity, Handle)>,
}

impl UndoBatch {
    pub(crate) fn new() -> Self {
        Self { pending: Vec::new(), durability: None, source_remote: None, at: 0, landed: Vec::new(), retry_safe: true, fresh: Vec::new() }
    }

    // Records a recreated emptied directory when a durable destination context is already open.
    pub(crate) fn touch_dir(&mut self, dir: Option<&Path>) {
        if let (Some(dir), Some((_, _, durability))) = (dir, &mut self.durability) {
            durability.touch(dir);
        }
    }

    fn source_is_remote(&mut self, to: &Path, dev: u64, mounts: &str) -> bool {
        if let Some((cached, remote)) = self.source_remote
            && cached == dev
        {
            return remote;
        }
        let remote = is_remote_mount(to, mounts);
        self.source_remote = Some((dev, remote));
        remote
    }

    // Returns the cached target Durability handle, flushing if the batch is full or the target device changed.
    fn target_durability(
        &mut self,
        dst_parent: &Path,
        mounts: &str,
        on_moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
    ) -> Result<&mut Durability, FleaError> {
        let same_parent = self.durability.as_ref().is_some_and(|(p, _, _)| p == dst_parent);
        let (dst_dev, dev_changed) = if same_parent {
            (self.durability.as_ref().and_then(|(_, d, _)| *d), false)
        } else {
            let dev = dst_parent.metadata().map(|m| m.dev()).ok();
            let changed = self.durability.as_ref().is_some_and(|(_, d, _)| *d != dev);
            (dev, changed)
        };
        if self.pending.len() >= BATCH_ITEMS || dev_changed {
            self.flush(mounts, on_moved)?;
            if dev_changed {
                self.durability = None;
            }
        }
        let (cached_parent, _, durability) = self
            .durability
            .get_or_insert_with(|| (dst_parent.to_path_buf(), dst_dev, Durability::begin(dst_parent)));
        if !same_parent && cached_parent != dst_parent {
            *cached_parent = dst_parent.to_path_buf();
        }
        Ok(durability)
    }

    pub(crate) fn move_step(
        &mut self,
        from: &Path,
        to: &Path,
        after: &ItemIdentity,
        mounts: &str,
        on_moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
    ) -> Result<(), FleaError> {
        let (current, nlink) = match ItemIdentity::inspect_with_links_in(to, mounts) {
            Ok(pair) => pair,
            Err(e) => {
                self.flush(mounts, on_moved)?;
                return Err(e);
            }
        };
        if !after.same_item(&current) && !after.renumbered(&current, mounts) {
            self.flush(mounts, on_moved)?;
            return Err(FleaError {
                where_: "undo".into(),
                path: to.to_string_lossy().into(),
                msg: "the moved item was replaced, so undo left it in place".into(),
            });
        }
        let rebase = after.unchanged_for_move(&current);
        let (src_dev, _, kind) = current.parts();
        // rename_path asks a server for both names itself, so they are compared here for a local item only.
        // Hard-linked files flush and use rename_path so unlinking one name never shifts a sibling's ctime in this batch.
        if kind != S_IFREG
            || nlink > 1
            || self.source_is_remote(to, src_dev, mounts)
            || is_same_item_for_move(to, from)
        {
            self.flush(mounts, on_moved)?;
            let (published, records) = rename_path_with_retry(to, from, &current, &mut self.retry_safe)?.map(|landed| (landed.item, landed.records)).unzip();
            self.landed.push(self.at);
            if rebase {
                let now = put_back(from, mounts)?;
                if let Some(now) = current.put_back(published, now) {
                    self.fresh.extend(records.flatten().map(|records| (now.clone(), records)));
                    on_moved(current, now);
                }
            }
            return Ok(());
        }
        let dst_parent = from.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("/"));
        let cancel = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| {};
        match rename_or_stage(
            to, from, current.clone(), force_copy(), &cancel, &mut sink, None,
            || self.target_durability(dst_parent, mounts, on_moved),
        ) {
            Ok(None) => {
                self.landed.push(self.at);
                if rebase {
                    match put_back(from, mounts) {
                        Ok(now) => {
                            if let Some(now) = current.put_back(None, now) { on_moved(current, now); }
                        }
                        Err(e) => {
                            self.flush(mounts, on_moved)?;
                            return Err(e);
                        }
                    }
                }
                Ok(())
            }
            Ok(Some(staged)) => {
                self.pending.push(UndoPending { staged, rebase, at: self.at });
                Ok(())
            }
            Err(mut fail) => {
                fail.error.where_ = "rename".into();
                self.retry_safe &= !fail.unverified_remnant;
                match fail.partial.as_deref() {
                    Some(partial) if partial == from && !fail.unverified_remnant => {
                        if let Err(cleanup) = take_back(from, fail.published.as_ref()) {
                            self.retry_safe = false;
                            fail.error.path = from.to_string_lossy().into();
                            fail.error.msg = format!("{}; the partial copy could not be removed: {}", fail.error.msg, cleanup);
                        }
                    }
                    Some(_) => self.retry_safe = false,
                    None => {}
                }
                self.flush(mounts, on_moved)?;
                Err(fail.error)
            }
        }
    }

    // Confirms staged undo copies, then verifies and removes each source; failed confirm keeps sources whole.
    pub(crate) fn flush(
        &mut self,
        _mounts: &str,
        on_moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
    ) -> Result<(), FleaError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let Some((_, _, durability)) = self.durability.as_mut() else {
            return Ok(());
        };
        let dsts: Vec<PathBuf> = self.pending.iter().map(|i| i.staged.dst.clone()).collect();
        if confirm_run(durability, &dsts).is_err() {
            let first = dsts.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let mut cleanup_err: Option<String> = None;
            for item in self.pending.drain(..) {
                match take_back(&item.staged.dst, Some(&item.staged.published)) {
                    Ok(()) => durability.forget_tree(&item.staged.dst),
                    Err(e) if cleanup_err.is_none() => cleanup_err = Some(e),
                    Err(_) => {}
                }
            }
            let msg = match cleanup_err {
                None => RENAME_UNCONFIRMED.to_string(),
                Some(why) => {
                    self.retry_safe = false;
                    format!("{DIR_UNCONFIRMED}; the new copy could not be removed: {why}")
                }
            };
            return Err(FleaError { where_: "rename".into(), path: first, msg });
        }
        let mut first_err: Option<FleaError> = None;
        for item in self.pending.drain(..) {
            let s = item.staged;
            let name = s.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let finished = finish_staged(&s, &name, durability);
            // A staged copy may be the only remaining name even when another step supplied the first error.
            match finished {
                StagedFinish::Moved => self.landed.push(item.at),
                StagedFinish::Gone(_) | StagedFinish::Unverified(_)
                    | StagedFinish::Failed(crate::backend::copyfile::Unmoved { retry_safe: false, .. }) => self.retry_safe = false,
                _ => {}
            }
            match finished {
                StagedFinish::Moved if item.rebase => on_moved(s.source, s.published),
                StagedFinish::Moved => {}
                StagedFinish::Changed(reason) | StagedFinish::Gone(reason) | StagedFinish::Unverified(reason) => {
                    first_err.get_or_insert(FleaError { where_: "move".into(), path: s.src.to_string_lossy().into(), msg: reason });
                }
                StagedFinish::Failed(failure) => { first_err.get_or_insert(failure.error); }
            }
        }
        match first_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

// What has the old name once an item went back to it.
fn put_back(from: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    #[cfg(test)]
    crate::backend::redo::preflight::run_after_rename(0);
    ItemIdentity::inspect_in(from, mounts)
}

fn take_back(path: &Path, published: Option<&ItemIdentity>) -> Result<(), String> {
    let Some(identity) = published else { return Err("the destination could not be verified".into()) };
    take_back_copy(path, identity, Made::default()).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "movebatch_undo_tests.rs"]
mod tests;
