// One top-level item of a transfer, copied or moved, with its journal step.
use super::{OpMsg, Pace};
use crate::backend::collide::{identity_in, Table};
use crate::backend::copyfile::{ahead::{Ahead, WINDOW}, copy_seen, move_any, Progress};
use crate::backend::menu_actions::Selected;
use crate::backend::opsdispatch::SELECTION_CHANGED;
use crate::backend::undo::{self, Step};
use crate::error::{io_message, FleaError};
use flea::bytename::exact;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::Sender;

// The request's own look at a source. The small files of a server are read ahead before it, so a silent one is met where Cancel is answered.
pub(super) fn look(
    (paths, dest): (&[String], &Path),
    selected: Option<Option<&Selected>>,
    ahead: Option<&mut Ahead>,
    cancel: &AtomicBool,
) -> Result<Metadata, String> {
    let src = exact(&paths[0]);
    let mut seen = None;
    if let Some(ahead) = ahead {
        // A name that is taken there may never be copied, so its file is not read ahead.
        let taken = |file: &PathBuf| file.file_name().is_none_or(|name| dest.join(name).symlink_metadata().is_ok());
        let beside = paths.iter().take(WINDOW).map(exact).take_while(|file| file.parent() == src.parent());
        let silent = ahead.silent;
        let files = beside.filter(|file| silent || !taken(file));
        ahead.read(dest, None, cancel, files).map_err(|e| e.msg)?;
        seen = ahead.seen(&src);
    }
    if let Some(item) = selected {
        let now = item.filter(|item| item.path == src).ok_or(SELECTION_CHANGED)?.current()?;
        return Ok(seen.unwrap_or(now));
    }
    seen.map_or_else(|| src.symlink_metadata().map_err(|error| io_message(&error)), Ok)
}

// A directory reports its tree's bytes so far and no total, and its partial journals in `steps` either way.
pub(super) fn one_item(
    item: super::TransferItem<'_>,
    moving: bool,
    cancel: &AtomicBool,
    tx: &Sender<OpMsg>,
    (settled, pace, table): (&AtomicU64, &Pace, &Table),
    steps: &mut Vec<Step>,
    durability: &mut crate::backend::durable::Durability,
) -> Result<(), FleaError> {
    let super::TransferItem { id, index, name, src, dst, source } = item;
    // scanned is still 0 while the sweep counts, and the batch's own total from the moment it settles.
    let mut sink = |done: u64, total: u64| pace.report(tx, id, (index, name), (done, total), settled);
    durability.landed = None;
    // Every file a request copies by itself lands in one folder, so that folder's device is read once.
    if !moving && durability.learned.dest_dev.is_none() {
        durability.learned.dest_dev = dst.parent().and_then(|dir| dir.metadata().ok()).map(|meta| meta.dev());
    }
    // The request's own look at the source answers for a file; a folder's list still takes its own.
    let file = source.is_file().then(|| source.len());
    let mut p = Progress { cancel, on_bytes: &mut sink, partial: None, tree: None, manifest: if moving { crate::backend::copymanifest::writer_for_move(src, dst) } else if file.is_some() { None } else { crate::backend::copymanifest::writer_for(src, dst) }, durability: Some(durability), for_move: moving };
    let mut outcome = if moving { move_any(src, dst, &mut p) } else { copy_seen(src, dst, &mut p, file) };
    pace.ended(index, name);
    match &mut outcome {
        Ok(()) if moving => steps.push(undo::moved(src, dst, source)?),
        Ok(()) => {
            let landed = p.durability.as_mut().and_then(|d| d.landed.take());
            let created = landed.map_or_else(|| identity_in(dst, table), Ok)?;
            steps.push(undo::copied_as(src, dst, source, created));
        }
        // The partial is this operation's, so it is journaled and undo removes it like any created path.
        Err(err) => {
            if let Some(path) = p.partial.take() {
                let (manifest, loud) = crate::backend::copymanifest::finish_loud(p.manifest.take());
                if let Some(e) = loud {
                    err.msg = crate::backend::ops::manifest_failed(&err.msg, &e);
                }
                match undo::copied_partial(src, &path, source, manifest) {
                    Ok(step) => steps.push(step),
                    Err(record) => err.msg = crate::backend::ops::unjournaled_partial(&err.msg, &path, &record.msg),
                }
            }
        }
    }
    outcome
}
