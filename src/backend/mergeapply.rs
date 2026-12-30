// Folder merge, second half: landing entries, manifests, and emptied-folder records.
use flea::bytename::ExactText as _;
use super::merge::{count_tree, real_dir};
pub(crate) use super::merge::Counts;
use crate::backend::collide::{Place, Policy};
use crate::backend::copyfile::{copy_seen_at, move_any_at, At, Progress};
use crate::backend::copymanifest::Writer;
use crate::backend::durable::Durability;
use crate::backend::opsreq::destdir::{open_child_held_dir, resolve_held_dir, HeldTarget};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::{from_io, FleaError};
use std::borrow::Cow;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

// The Replace session one transfer shares across its merges lives beside this file, under the file budget.
#[path = "replacedefer.rs"]
mod replacedefer;
pub(crate) use replacedefer::{replacing_deferred, Deferred};
// The seven things one landing carries besides its two paths, so land_one takes three arguments.
pub(crate) struct LandCtx<'a> {
    pub moving: bool,
    pub cancel: &'a AtomicBool,
    pub sink: &'a mut dyn FnMut(u64, u64),
    pub carried: &'a mut u64,
    pub manifest: &'a mut Option<Writer>,
    pub ctx: &'a mut Durability,
    pub steps: &'a mut Vec<Step>,
}

#[cfg(test)]
thread_local! { static FAIL_JOURNAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

// Journals a move the walker already landed; a journal the drive will not take fails the land instead of omitting it.
fn journal_moved_at(steps: &mut Vec<Step>, src: &Path, to: At<'_>) -> Result<(), FleaError> {
    #[cfg(test)]
    if FAIL_JOURNAL.with(|fail| fail.get()) {
        return Err(FleaError { where_: "journal".into(), path: to.named.to_string_lossy().into(), msg: "test journal refusal".into() });
    }
    let meta = to.at.symlink_metadata().map_err(|e| from_io("move", &to.named.to_string_lossy(), &e))?;
    steps.push(undo::moved_with_identity(src, to.named, ItemIdentity::record(&meta), ItemIdentity::record(&meta)));
    Ok(())
}

// Copies or moves one entry through its already-pinned parent and journals a move.
fn land_one_at(src: &Path, to: At<'_>, land: &mut LandCtx) -> Result<(), FleaError> {
    let mut p = Progress { cancel: land.cancel, on_bytes: &mut *land.sink, partial: None, tree: Some(*land.carried),
        manifest: land.manifest.take(), durability: Some(&mut *land.ctx), for_move: land.moving, copied_entries: 0 };
    let r = if land.moving { move_any_at(src, to, &mut p) } else { copy_seen_at(src, to, &mut p, None) };
    *land.carried = p.tree.unwrap_or(*land.carried);
    if !land.moving { *land.manifest = p.manifest.take(); }
    if r.is_ok() && land.moving { journal_moved_at(land.steps, src, to)?; }
    r
}

#[cfg(test)]
fn journal_moved(steps: &mut Vec<Step>, src: &Path, to: &Path) -> Result<(), FleaError> { journal_moved_at(steps, src, At { at: to, named: to }) }
#[cfg(test)]
fn land_one(src: &Path, to: &Path, land: &mut LandCtx) -> Result<(), FleaError> { land_one_at(src, At { at: to, named: to }, land) }

// Merges one top-level folder into the destination; inner failures collect and the top answers once.
#[allow(clippy::too_many_arguments)]
pub(crate) fn merge_folder(
    id: usize,
    src: &Path,
    dst_top: &Path,
    dest: &Path,
    moving: bool,
    inner: &Policy,
    steps: &mut Vec<Step>,
    cancel: &AtomicBool,
    tx: &Sender<crate::backend::opsreq::OpMsg>,
    index: usize,
    name: &str,
    settled: &std::sync::atomic::AtomicU64,
    ctx: &mut Durability,
    counts: &mut Counts,
) -> Result<(), FleaError> {
    const EVERY: Duration = Duration::from_millis(150);
    let mut last = Instant::now() - EVERY;
    let mut sink = |done: u64, total: u64| {
        if last.elapsed() < EVERY {
            return;
        }
        last = Instant::now();
        let _ = tx.send(crate::backend::opsreq::OpMsg::Progress { id, index, name: name.to_string(),
            bytes: done, total, scanned: settled.load(Ordering::Relaxed) });
    };
    let mut carried: u64 = 0;
    // Moves journal per-file steps, so no manifest; copies keep one manifest for the whole folder.
    let mut manifest = if moving { None } else { ctx.manifests.writer(src, dst_top) };
    // The top folder already exists, so only its children are recorded; recording it would risk it on undo.
    let mut deferred = Deferred::begin();
    let table = crate::backend::collide::Table::read(dst_top);
    let r = merge_into(src, dst_top, dest, moving, inner, &table, steps, cancel, &mut sink, &mut carried, &mut manifest, ctx, counts, &mut deferred);
    if let Err(e) = deferred.settle(steps) {
        ctx.note_deferred_sync_error(&e);
    }
    if moving {
        remove_emptied(src, steps, ctx);
        r
    } else {
        finish_manifest(src, dst_top, manifest, steps, &r, counts.merged)
    }
}

// The manifest names only what the merge created, so undo removes those and never a file already there.
fn finish_manifest(src: &Path, dst_top: &Path, manifest: Option<Writer>, steps: &mut Vec<Step>, r: &Result<(), FleaError>, merged: usize) -> Result<(), FleaError> {
    let Some(writer) = manifest else {
        if merged > 0 {
            eprintln!("flea: merge of {} left {} items without a manifest; undo restores replaced files only", dst_top.display(), merged);
        }
        return r.as_ref().map(|_| ()).map_err(clone_err);
    };
    let (handle, loud) = crate::backend::copymanifest::finish_loud(Some(writer));
    if let Some(e) = loud {
        let mut err = r.as_ref().err().map(clone_err).unwrap_or_else(|| FleaError { where_: "transfer".into(), path: dst_top.to_string_lossy().to_string(), msg: String::new() });
        err.msg = crate::backend::ops::manifest_failed(&err.msg, &e);
        return Err(err);
    }
    if let Some(handle) = handle
        && let Ok(meta) = src.symlink_metadata() {
            let source = ItemIdentity::record(&meta);
            if let Ok(step) = undo::merged_partial(src, dst_top, source, Some(handle)) {
                steps.push(step);
            }
        }
    r.as_ref().map(|_| ()).map_err(clone_err)
}

fn clone_err(e: &FleaError) -> FleaError {
    FleaError { where_: e.where_.clone(), path: e.path.clone(), msg: e.msg.clone() }
}

// How many failures the item error names before it counts the rest.
const REPORTED_FAILURES: usize = 3;

struct Fold<'a> {
    dest: &'a Path,
    inner: &'a Policy,
    table: &'a crate::backend::collide::Table,
    land: LandCtx<'a>,
    counts: &'a mut Counts,
    deferred: &'a mut Deferred,
    batch: crate::backend::movebatch::merge_batch::MergeBatch,
}

impl Fold<'_> {
    fn close_batch(&mut self) {
        if self.land.moving { self.batch.close(self.land.steps, self.land.ctx, self.counts); }
    }
}

// Folds one source directory into its destination twin, batching cross-device file moves.
#[allow(clippy::too_many_arguments)]
fn merge_into(
    src_dir: &Path,
    dst_dir: &Path,
    dest: &Path,
    moving: bool,
    inner: &Policy,
    table: &crate::backend::collide::Table,
    steps: &mut Vec<Step>,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(u64, u64),
    carried: &mut u64,
    manifest: &mut Option<Writer>,
    ctx: &mut Durability,
    counts: &mut Counts,
    deferred: &mut Deferred,
) -> Result<(), FleaError> {
    let before = counts.failed.len();
    let mut fold = Fold {
        dest, inner, table, counts, deferred,
        land: LandCtx { moving, cancel, sink, carried, manifest, ctx, steps },
        batch: crate::backend::movebatch::merge_batch::MergeBatch::new(src_dir),
    };
    let walked = match resolve_held_dir(dst_dir) {
        Ok(pinned_dir) => merge_dir(&mut fold, src_dir, dst_dir, &pinned_dir),
        Err(e) => {
            let err = e.to_write_error("transfer", dst_dir);
            fold.counts.failed.push(format!("{}: {}", dst_dir.strip_prefix(dest).unwrap_or(dst_dir).to_string_lossy(), err.msg));
            Err(err)
        }
    };
    fold.close_batch();
    walked?;
    let own = &fold.counts.failed[before..];
    if own.is_empty() {
        Ok(())
    } else {
        let shown = own.iter().take(REPORTED_FAILURES).cloned().collect::<Vec<_>>().join("; ");
        let msg = if own.len() > REPORTED_FAILURES { format!("{shown}; and {} more", own.len() - REPORTED_FAILURES) } else { shown };
        Err(FleaError { where_: "transfer".into(), path: dst_dir.to_string_lossy().to_string(), msg })
    }
}

fn merge_dir(fold: &mut Fold<'_>, src_dir: &Path, dst_dir: &Path, pinned_dir: &HeldTarget<'_>) -> Result<(), FleaError> {
    let dir_rel = dst_dir.strip_prefix(fold.dest).unwrap_or(dst_dir).to_string_lossy().to_string();
    let dir_remote = fold.table.for_dir(dst_dir);
    let entries = std::fs::read_dir(src_dir).map_err(|e| {
        let err = from_io("transfer", &src_dir.to_string_lossy(), &e);
        fold.counts.failed.push(format!("{dir_rel}: {}", err.msg));
        err
    })?;
    let mut outcome = Ok(());
    for entry in entries {
        if fold.land.cancel.load(Ordering::Relaxed) {
            outcome = Err(FleaError { where_: "copy".into(), path: dst_dir.to_string_lossy().to_string(), msg: "cancelled".into() });
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                let err = from_io("transfer", &src_dir.to_string_lossy(), &e);
                fold.counts.failed.push(format!("{dir_rel}: {}", err.msg));
                outcome = Err(err);
                break;
            }
        };
        let name = entry.file_name();
        // A name the drive refuses is looked for, and lands, under the name Rename gives it.
        let landed = crate::backend::fatnames::inside_leaf(&name, fold.land.ctx.rename_fat);
        let (src_inner, dst_inner) = (src_dir.join(&name), dst_dir.join(&landed));
        let pinned_inner = if pinned_dir.is_pinned() { Cow::Owned(pinned_dir.path().join(&landed)) } else { Cow::Borrowed(dst_inner.as_path()) };
        let rel = dst_inner.strip_prefix(fold.dest).unwrap_or(&dst_inner).to_string_lossy().to_string();
        let Ok(meta) = src_inner.symlink_metadata() else {
            fold.counts.failed.push(format!("{rel}: gone before it could be merged"));
            continue;
        };
        if pinned_inner.symlink_metadata().is_err() {
            let dst_at = At { at: &pinned_inner, named: &dst_inner };
            if fold.land.moving && fold.batch.can_stage(&meta) {
                if let Err(e) = fold.batch.land_file_at(&src_inner, dst_at, rel, false, &meta, &mut fold.land, fold.counts) { outcome = Err(e); break; }
                continue;
            }
            fold.close_batch();
            let n = count_tree(&src_inner);
            match land_one_at(&src_inner, dst_at, &mut fold.land) {
                Ok(()) => fold.counts.merged += n,
                Err(e) if crate::backend::collide::cancelled(&e.msg) => { outcome = Err(e); break; }
                Err(e) => fold.counts.failed.push(format!("{rel}: {}", e.msg)),
            }
            continue;
        }
        if meta.is_dir() && !meta.file_type().is_symlink() && real_dir(&pinned_inner) {
            // A nested fold steps one child from pinned_dir (O(1) per depth) and shares counts.
            let nested = match open_child_held_dir(pinned_dir, &dst_inner, &landed) {
                Ok(child) => merge_dir(fold, &src_inner, &dst_inner, &child),
                Err(e) => {
                    let err = e.to_write_error("transfer", &dst_inner);
                    fold.counts.failed.push(format!("{rel}: {}", err.msg));
                    Err(err)
                }
            };
            if nested.is_err() && (fold.land.cancel.load(Ordering::Relaxed) || nested.as_ref().is_err_and(|e| crate::backend::collide::cancelled(&e.msg))) {
                outcome = nested;
                break;
            }
            if fold.land.moving { fold.batch.defer_emptied(src_inner, fold.land.steps, fold.land.ctx); }
            continue;
        }
        // Files that exist in both take the second card's answer, asked once before anything was written.
        match fold.inner.place_in(&src_inner, dst_inner.clone(), false, fold.land.moving, fold.table, dir_remote) {
            Place::Skip => fold.counts.skipped += 1,
            Place::Refuse(err) => { fold.close_batch(); fold.counts.failed.push(format!("{rel}: {err}")); }
            Place::Land { to, replace } => {
                let kept = to != dst_inner;
                let live_to = if !pinned_dir.is_pinned() { Cow::Borrowed(to.as_path()) }
                    else if !kept { Cow::Borrowed(pinned_inner.as_ref()) }
                    else if let Some(leaf) = to.file_name() && to.parent() == Some(dst_dir) { Cow::Owned(pinned_dir.path().join(leaf)) }
                    else { Cow::Borrowed(to.as_path()) };
                let dst_at = At { at: &live_to, named: &to };
                if fold.land.moving && !replace && fold.batch.can_stage(&meta) {
                    if let Err(e) = fold.batch.land_file_at(&src_inner, dst_at, rel, kept, &meta, &mut fold.land, fold.counts) { outcome = Err(e); break; }
                    continue;
                }
                fold.close_batch();
                let n = count_tree(&src_inner);
                // Replace trashes then creates exclusively, through the merge's deferred batch.
                let r = if replace {
                    let l = &mut fold.land;
                    replacing_deferred(&dst_inner, l.steps, fold.deferred, l.cancel, |steps| {
                        let mut land = LandCtx { moving: l.moving, cancel: l.cancel, sink: &mut *l.sink, carried: &mut *l.carried, manifest: &mut *l.manifest, ctx: &mut *l.ctx, steps };
                        land_one_at(&src_inner, dst_at, &mut land)
                    })
                } else { land_one_at(&src_inner, dst_at, &mut fold.land) };
                match r {
                    Ok(()) => { fold.counts.merged += n; fold.counts.kept_both += usize::from(kept); }
                    Err(e) if crate::backend::collide::cancelled(&e.msg) => { outcome = Err(e); break; }
                    Err(e) => fold.counts.failed.push(format!("{rel}: {}", e.msg)),
                }
            }
        }
    }
    outcome
}

// The journal steps a merge move records for the folders it emptied, kept beside the fold.

// Permission bits alone, the way the tree masks a mode everywhere else.
const MODE_BITS: u32 = 0o7777;

// The mode is read before the remove, so undo recreates the folder as it was, not as the umask would make it.
pub(crate) fn removed_empty_dir(path: &std::path::Path) -> Result<Step, FleaError> {
    let mode = path.symlink_metadata().map(|meta| meta.permissions().mode() & MODE_BITS)
        .map_err(|e| from_io("journal", &path.to_string_lossy(), &e))?;
    Ok(Step::RemovedEmptyDir { path: path.to_path_buf(), mode })
}

// Removes a source folder the merge emptied and journals it only when the remove landed.
pub(crate) fn remove_emptied(path: &Path, steps: &mut Vec<Step>, ctx: &mut Durability) {
    let removed = removed_empty_dir(path).ok();
    if std::fs::remove_dir(path).is_ok() {
        ctx.retire_removed_dir(path);
        steps.extend(removed);
    }
}

// Only a folder this operation emptied: a gone parent or a taken name refuses and creates nothing.
pub(crate) fn recreate_emptied(path: &PathBuf, mode: u32) -> Result<(), FleaError> {
    if path.symlink_metadata().is_ok() {
        return Err(FleaError { where_: "undo".into(), path: path.to_string_lossy().into(),
            msg: "another item now has the emptied folder's name, so undo left the moved items in place".into() });
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let held = match parent {
        // Followed, so a folder reached through a symlinked name still counts as there.
        Some(dir) => dir.metadata().map(|meta| meta.is_dir()).unwrap_or(false),
        None => false,
    };
    if !held {
        return Err(FleaError { where_: "undo".into(), path: path.to_string_lossy().into(),
            msg: "the emptied folder's parent is gone, so undo left the moved items in place".into() });
    }
    std::fs::DirBuilder::new().mode(mode).create(path).map_err(|e| from_io("undo", &path.to_string_lossy(), &e))?;
    // The builder's mode passes through the umask, so the exact bits are set after the create.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| from_io("undo", &path.to_string_lossy(), &e))
}

// Redo takes an emptied folder away again, so the folder must still be the one undo left.
pub(crate) fn check_emptied(step: &Step) -> Result<(), FleaError> {
    let Step::RemovedEmptyDir { path, .. } = step else { return Ok(()) };
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(FleaError { where_: "redo".into(), path: path.to_string_lossy().into(),
            msg: "the emptied folder was replaced; redo left it in place".into() }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(FleaError { where_: "redo".into(), path: path.to_string_lossy().into(),
            msg: "the emptied folder is already gone; redo left it in place".into() }),
        Err(e) => Err(from_io("redo", &path.to_string_lossy(), &e)),
    }
}

// The Moved replays above emptied it again, so redo takes it away as the operation did.
pub(crate) fn redo_emptied(path: &Path, mode: u32, steps: &mut Vec<Step>) -> Result<(), FleaError> {
    std::fs::remove_dir(path).map_err(|e| from_io("redo", &path.to_string_lossy(), &e))?;
    steps.push(Step::RemovedEmptyDir { path: path.to_path_buf(), mode });
    Ok(())
}

// The shared journal's wire arm for the step above, beside the codec that owns the version.
pub(crate) fn encode_emptied(path: &Path, mode: u32) -> crate::jsondoc::Json {
    super::undocodec::obj(vec![
        ("k", super::undocodec::s("re")),
        ("path", super::undocodec::s(&path.exact_text())),
        ("mode", super::undocodec::n(mode)),
    ])
}

pub(crate) fn decode_emptied(pairs: &[(String, crate::jsondoc::Json)]) -> Option<Step> {
    let path = super::undocodec::checked_path(super::undocodec::get(pairs, "path")?)?;
    let mode = super::undocodec::parse_u32(super::undocodec::get(pairs, "mode")?)?;
    Some(Step::RemovedEmptyDir { path, mode })
}

// A merge top journals `"merge":1` beside its copy fields; an older journal has no key and reads as a plain copy.
pub(crate) fn mark_merge(mut pairs: Vec<(&'static str, crate::jsondoc::Json)>, merge: bool) -> Vec<(&'static str, crate::jsondoc::Json)> {
    if merge {
        pairs.push(("merge", super::undocodec::n(1)));
    }
    pairs
}

pub(crate) fn decode_merge(pairs: &[(String, crate::jsondoc::Json)]) -> bool {
    super::undocodec::get(pairs, "merge").and_then(super::undocodec::parse_u32) == Some(1)
}

#[cfg(test)]
#[path = "mergeapply_tests.rs"]
mod tests;

// A merge undone outside its own window refuses, because only that window's manifest may take entries away.
pub(crate) fn merge_foreign_undo(to: &Path) -> FleaError {
    FleaError { where_: "undo".into(), path: to.to_string_lossy().into(),
        msg: "this merge can be undone only in the window that made it, so undo left the merged items in place".into() }
}
