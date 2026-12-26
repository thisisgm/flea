// Undo of a bulk rename that went through temporary names: nothing moves before every item and every name was looked at, and a failure names what stays hidden.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::batch::{side_by_side, workers_for};
use crate::backend::{iomount, mountinfo::ByParent};
use crate::error::{from_io, io_message, FleaError};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;

const REPLACED: &str = "the moved item was replaced, so undo left it in place";

fn temporary(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(TEMP_PREFIX.as_bytes()))
}

// Only a rename that finished. An interrupted one starts with hidden files, and the step by step Undo brings back every one it can.
// Not where inode numbers can change with the name, on FUSE drives and on shares of one: after a refused Undo an older one could take the wrong item.
pub(super) fn handles(entry: &Entry, mounts: &str) -> bool {
    if entry.op != "bulkrename" || !moves(entry).any(|(source, ..)| temporary(source)) {
        return false;
    }
    let mut places = HashSet::new();
    for step in &entry.steps {
        let Step::Moved { from, to, .. } = step else {
            return false;
        };
        places.remove(from.as_path());
        places.insert(to.as_path());
    }
    let mut asked = None;
    !places.into_iter().any(temporary)
        && !moves(entry).any(|(_, dest, after, before)| {
            // Of `before`, because a later move to another drive rewrites `after` in the last step of an item.
            let drive = Some(before.parts().0);
            // So an item that went through a hidden name is judged by its first step, and one that did not by its birth time as well.
            let renumbered = !temporary(dest) && before.parts() != after.parts() && before.born() == after.born();
            (renumbered && before.on_share(mounts)) || (std::mem::replace(&mut asked, drive) != drive && before.on_fuse(mounts))
        })
}

// Newest first: where the item is now, where it goes, and what was recorded of it under each of the two names.
fn moves(entry: &Entry) -> impl Iterator<Item = (&Path, &Path, &ItemIdentity, &ItemIdentity)> {
    entry.steps.iter().rev().filter_map(|step| match step {
        Step::Moved { from, to, before, after, .. } => Some((to.as_path(), from.as_path(), after, before)),
        _ => None,
    })
}

fn look(path: &Path, mounts: &str, local: bool) -> Result<ItemIdentity, FleaError> {
    if local {
        let meta = path.symlink_metadata().map_err(|e| from_io("journal", &path.display().to_string(), &e))?;
        return Ok(ItemIdentity::record(&meta));
    }
    ItemIdentity::inspect_in(path, mounts)
}

// Every item is there and is the one that was renamed, and every other name this Undo needs is free. Otherwise nothing moves.
pub(super) fn check(entry: &Entry, mounts: &str) -> Result<(), FleaError> {
    // For each name that a step gives: the item that will be there.
    let (mut given, mut ours) = (HashMap::new(), Vec::new());
    for (source, dest, after, _) in moves(entry) {
        let item = match given.get(source) {
            None => {
                ours.push((source, after));
                after
            }
            // A move to another drive and back since makes the item a new one, and only its last step knows.
            Some(&item) if after.same_item(item) => item,
            Some(_) => return Err(refused(source, REPLACED)),
        };
        given.insert(dest, item);
    }
    for (source, _) in &ours {
        given.remove(source);
    }
    let names: Vec<_> = given.into_keys().collect();
    // One folder, so one answer tells whether it is a local disk and how many questions it takes at a time.
    let Some((first, _)) = ours.first() else {
        return Ok(());
    };
    let class = iomount::cached_table_for(mounts).map(ByParent::new).map(|mut parents| parents.classify_nofollow(first));
    let local = matches!(class, Some((_, false)));
    let workers = first.parent().map_or(1, |folder| workers_for(folder, ours.len()));
    let (_, wrong) = side_by_side(workers, &ours, |(source, after)| {
        if after.same_item(&look(source, mounts, local)?) {
            return Ok(());
        }
        Err(refused(source, REPLACED))
    });
    if let Some(error) = wrong {
        return Err(error);
    }
    let known: HashSet<_> = ours.iter().map(|(_, after)| after.parts()).collect();
    let (_, taken) = side_by_side(workers, &names, |name| match look(name, mounts, local) {
        // On a drive that ignores case an old name can show the item itself.
        Ok(there) if known.contains(&there.parts()) => Ok(()),
        Ok(_) => Err(refused(name, &exists())),
        Err(error) if error.msg == io_message(&ErrorKind::NotFound.into()) => Ok(()),
        Err(error) => Err(error),
    });
    taken.map_or(Ok(()), Err)
}

fn refused(path: &Path, msg: &str) -> FleaError {
    FleaError { where_: "undo".into(), path: path.to_string_lossy().into(), msg: msg.into() }
}

fn exists() -> String {
    io_message(&ErrorKind::AlreadyExists.into())
}

// A failure after `done` steps can leave files under temporary names. The steps tell the names, because the drive may be gone by now.
pub(super) fn name_hidden(entry: &Entry, done: usize, mut error: FleaError) -> FleaError {
    if entry.op != "bulkrename" {
        return error;
    }
    let steps = &entry.steps[..entry.steps.len().saturating_sub(done)];
    let mut places = BTreeSet::new();
    for step in steps {
        if let Step::Moved { from, to, .. } = step {
            places.remove(from);
            places.insert(to);
        }
    }
    // An error about the name the failed step went to: the item may have moved before the answer was lost, unless the name was taken.
    if let Some(Step::Moved { from, .. }) = steps.last()
        && error.path == from.to_string_lossy()
        && error.msg != exists()
    {
        places.insert(from);
    }
    places.retain(|place| temporary(place));
    let Some(place) = places.first() else {
        return error;
    };
    // The window shows the lines after the first one in full, for "undo" only. A bulk rename stays in one folder.
    let line = match places.len() {
        1 => place.display().to_string(),
        count => format!("{}* ({count} items)", place.with_file_name(TEMP_PREFIX).display()),
    };
    error.where_ = "undo".into();
    error.msg.push_str(&format!("\nfiles may remain under hidden names:\n{line}"));
    error
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
