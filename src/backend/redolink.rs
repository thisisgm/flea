// A link made again in the folder it was made in, which stays open from its check to the last look at the link.
use super::{error, same_folder, ReplayStep};
use crate::backend::collide::kept_in_trash;
use crate::backend::fsinfo::magic_of;
use crate::backend::iomount;
use crate::backend::link::{self, LinkKind};
use crate::backend::opsdispatch::{inspect_made_link, remove_made_link};
use crate::backend::opsreq::destdir::{put_back, trash_one_held, DestDir};
use crate::backend::trash::Entry;
use crate::backend::undo::{ItemIdentity, Step};
use crate::error::{from_io, io_message, FleaError};
use std::path::Path;

pub(super) const REPLACED: &str = "the destination folder was replaced, so nothing was redone";

pub(super) const UNPROVEN: &str =
    "the destination folder could not be confirmed, so nothing was redone";

// The folder a name leads to, through a link if it is one.
fn folder_of(path: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    let owned = path.to_path_buf();
    let read = iomount::call(path, mounts, "journal", move || owned.metadata());
    let meta = read?.map_err(|e| error(path, &io_message(&e)))?;
    Ok(ItemIdentity::record(&meta))
}

fn leads(parent: &Path, folder: &ItemIdentity, mounts: &str) -> Result<(), FleaError> {
    if same_folder(folder, &folder_of(parent, mounts)?, || magic_of(parent)) {
        return Ok(());
    }
    Err(error(parent, REPLACED))
}

// The folder an undo took the link at `path` from, for its redo, while that path still leads there. Asked outside the
// journal's lock.
pub(crate) fn undone_in(
    path: &Path,
    folder: ItemIdentity,
    mounts: &str,
) -> Result<ItemIdentity, FleaError> {
    leads(path.parent().unwrap_or(path), &folder, mounts).map(|()| folder)
}

// The recorded parent, and the folder the record proves the link was made in. A record without the folder is an older one:
// its parent is that folder, unless it is a link that may lead elsewhere now.
fn made_in(saved: &ReplayStep) -> Result<(&Path, &ItemIdentity, &ItemIdentity), FleaError> {
    let Some((parent, recorded)) = &saved.parent else {
        let path = super::destination(&saved.step).unwrap_or(Path::new(""));
        return Err(error(path, "the destination has no absolute parent"));
    };
    let folder = saved.folder.as_ref().unwrap_or(recorded);
    if !folder.is_dir() {
        return Err(error(parent, UNPROVEN));
    }
    Ok((parent, recorded, folder))
}

// The folder at `parent`, held open, or None when that name leads to another one than `made_in` by now.
pub(crate) fn reopen(parent: &Path, made_in: &ItemIdentity) -> std::io::Result<Option<DestDir>> {
    let folder = DestDir::recorded(parent)?;
    let same = same_folder(made_in, &folder.identity()?, || magic_of(folder.at()));
    Ok(same.then_some(folder))
}

// What `replay` would refuse for its folder, asked while nothing has changed yet.
pub(super) fn check(saved: &ReplayStep, mounts: &str) -> Result<(), FleaError> {
    if !matches!(saved.step, Step::Linked { .. }) {
        return Ok(());
    }
    let (parent, _, folder) = made_in(saved)?;
    leads(parent, folder, mounts)
}

// Whether `link` was made in place of the item the step before it trashed.
pub(super) fn replaces(link: Option<&ReplayStep>, original: &ReplayStep) -> bool {
    match (link.map(|link| &link.step), &original.step) {
        (Some(Step::Linked { path, .. }), Step::Trashed(entry)) => *path == entry.original,
        _ => false,
    }
}

// Moves the item a link is to replace to the Trash, from the held folder and only while it is the item recorded.
fn displace(original: &ReplayStep, path: &Path, at: &Path) -> Result<Entry, FleaError> {
    let there = ItemIdentity::inspect(at)?;
    let recorded = original.input.as_ref();
    if !recorded.is_some_and(|recorded| recorded.unchanged_for_move(&there)) {
        return Err(error(path, super::CHANGED));
    }
    trash_one_held(at).map_err(|why| error(path, &why))
}

// The same exclusive create as the first time, so a name taken since refuses; `notes` takes what a landed link left behind.
// The item it replaces, if any, goes to the Trash first, and comes back to the same held folder when the link does not land.
pub(super) fn replay(
    (saved, original): (&ReplayStep, Option<&ReplayStep>),
    (path, source, kind): (&Path, &Path, &LinkKind),
    steps: &mut Vec<Step>,
    notes: &mut Vec<String>,
) -> Result<(), FleaError> {
    let (parent, recorded, made_in) = made_in(saved)?;
    let Some(leaf) = path.file_name() else {
        return Err(error(path, "the link has no name"));
    };
    let folder = reopen(parent, made_in)
        .map_err(|e| from_io("redo", &parent.to_string_lossy(), &e))?
        .ok_or_else(|| error(parent, REPLACED))?;
    // The recorded folder still has its name, and that name leads to the folder held open here.
    let stands = || {
        let there = ItemIdentity::inspect(parent)?;
        if same_folder(recorded, &there, || magic_of(parent)) && folder.leads() {
            return Ok(());
        }
        Err(error(parent, REPLACED))
    };
    stands()?;
    let at = folder.at().join(leaf);
    let said = |e: FleaError| error(path, &folder.say(e.msg));
    let input = saved.input.as_ref().map(link::Asked::Snapshot);
    let displaced = original.map(|original| displace(original, path, &at));
    let displaced = displaced.transpose().map_err(said)?;
    let mut land = || {
        let (made, left) = link::place(kind, source, &at, input).map_err(|unplaced| {
            let mut e = unplaced.error;
            if let Some(kept) = unplaced.kept {
                e.msg = format!("{}; {kept}", e.msg);
            }
            said(e)
        })?;
        notes.extend(left);
        let kept = inspect_made_link(&at).and_then(|there| {
            if !made.same_item(&there) {
                return Err(error(path, link::TAKEN));
            }
            stands().map(|()| there)
        });
        kept.map_err(|e| {
            let mut e = said(e);
            if let Err(why) = remove_made_link(&at, &made, source, kind) {
                let shown = path.display();
                e.msg = format!("{}; the link at {shown} could not be removed: {why}", e.msg);
            }
            e
        })
    };
    let landed = land();
    // An item that is back leaves no step. One that is still in the Trash does, and undo can try again: with no link
    // beside it the step has to name its folder itself.
    let returned = |entry: &Entry| landed.is_err() && put_back(entry).is_ok();
    let trashed = displaced.filter(|entry| !returned(entry));
    let stranded = trashed.is_some();
    steps.extend(trashed.map(|entry| {
        let original = path.to_path_buf();
        let folder = landed.is_err().then(|| Box::new(made_in.clone()));
        Step::Trashed(Entry {
            original,
            folder,
            ..entry
        })
    }));
    let identity = landed.map_err(|mut e| {
        if stranded {
            e.msg = kept_in_trash(&e.msg);
        }
        e
    })?;
    steps.push(Step::Linked {
        path: path.to_path_buf(),
        source: source.to_path_buf(),
        kind: kind.clone(),
        identity,
    });
    Ok(())
}

#[cfg(test)]
#[path = "redolink_tests.rs"]
mod tests;
