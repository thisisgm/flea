// Undo of a bulk rename that went through temporary names: nothing moves before every item and every name was looked at, and a failure names what stays hidden.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::batch::{first_alone, side_by_side, workers_for};
use crate::backend::iomount;
use crate::backend::mountinfo::{ByParent, MountTable};
use crate::backend::statx::fresh::Share;
use crate::error::{from_io, io_message, FleaError};
use flea::bytename::path_text;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const REPLACED: &str = "the moved item was replaced, so undo left it in place";

// The names that bulkrename.rs moved an item to for a while. It does that before anything else, with one process number and a
// count of the steps in the name, so a file that a person called ".flea-bulk-4711-0-1" is none of them.
fn hidden_names(entry: &Entry) -> HashSet<&Path> {
    let places = entry.steps.iter().filter_map(|step| if let Step::Moved { to, .. } = step { Some(to.as_path()) } else { None });
    let mut process = None;
    let mut ours = |at, to| numbers(to).is_some_and(|(id, count)| count == at && *process.get_or_insert(id) == id);
    places.enumerate().take_while(|(at, to)| ours(*at, to)).map(|(_, to)| to).collect()
}

// Sample input: ".flea-bulk-4711-0-1" gives 4711 and 0, ".flea-bulk-notes" gives nothing.
fn numbers(path: &Path) -> Option<(usize, usize)> {
    let rest = path.file_name()?.to_str()?.strip_prefix(TEMP_PREFIX)?;
    let parts: Vec<usize> = rest.split('-').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    if let [process, count, _] = parts[..] { Some((process, count)) } else { None }
}

// Nothing moves when this fails, so its error needs no word about hidden names.
pub(super) fn look_first(entry: &Entry, mounts: &str) -> Result<(), FleaError> {
    if handles(entry, mounts) { check(entry, mounts) } else { Ok(()) }
}

// Only a rename that finished. An interrupted one starts with hidden files, and the step by step Undo brings back every one it can.
// Not where inode numbers can change with the name, on FUSE drives and on shares of one: after a refused Undo an older one could take the wrong item.
fn handles(entry: &Entry, mounts: &str) -> bool {
    let hidden = hidden_names(entry);
    if entry.op != "bulkrename" || hidden.is_empty() {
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
    places.is_disjoint(&hidden)
        && !moves(entry).any(|(_, dest, after, before)| {
            // Of `before`, because a later move to another drive rewrites `after` in the last step of an item.
            let drive = Some(before.parts().0);
            // So an item that went through a hidden name is judged by its first step, and one that did not by its birth time as well.
            let renumbered = !hidden.contains(dest) && before.parts() != after.parts() && before.born() == after.born();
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

// A name to look at, with the drive it is on: another drive can be mounted right on it.
struct Look<'a> {
    path: &'a Path,
    mount: PathBuf,
    remote: bool,
}

impl Look<'_> {
    // A drive that does not answer costs a few seconds, not the whole Undo.
    fn item(&self) -> Result<ItemIdentity, FleaError> {
        let path = self.path.to_path_buf();
        let asked = iomount::call_classified(self.path, Cow::Borrowed(&*self.mount), self.remote, "journal", move || path.symlink_metadata());
        asked?.map(|meta| ItemIdentity::record(&meta)).map_err(|error| from_io("journal", &path_text(self.path), &error))
    }
}

// Every item is there and is the one that was renamed, and every other name this Undo needs is free. Otherwise nothing moves.
fn check(entry: &Entry, mounts: &str) -> Result<(), FleaError> {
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
    let Some((first, item)) = ours.first().copied() else {
        return Ok(());
    };
    // Another computer can have changed a name since. A bulk rename stays in one folder.
    if let (share @ Share::Nfs, Some(folder)) = (item.share(mounts), first.parent()) {
        let at = folder.to_path_buf();
        iomount::call_nofollow(folder, mounts, "undo", move || share.ask_folder(&at))?;
    }
    // Which drive each name is on, asked here because only this thread holds the mount table.
    let mut drives = ByParent::new(iomount::cached_table_for(mounts).unwrap_or_else(|| Arc::new(MountTable::parse_shared(mounts.into()))));
    let mut look = |path| {
        let (mount, remote) = drives.classify_nofollow(path);
        Look { path, mount, remote }
    };
    let items: Vec<_> = ours.iter().map(|(source, after)| (look(source), *after)).collect();
    let names: Vec<_> = given.into_keys().map(look).collect();
    let workers = first.parent().map_or(1, |folder| workers_for(folder, items.len()));
    let (_, wrong) = first_alone(workers, &items, |(look, after)| {
        if after.same_item(&look.item()?) {
            return Ok(());
        }
        Err(refused(look.path, REPLACED))
    });
    if let Some(error) = wrong {
        return Err(error);
    }
    let (_, taken) = side_by_side(workers, &names, |look| match look.item() {
        Ok(_) => Err(refused(look.path, &exists())),
        Err(error) if error.msg == io_message(&ErrorKind::NotFound.into()) => Ok(()),
        Err(error) => Err(error),
    });
    taken.map_or(Ok(()), Err)
}

fn refused(path: &Path, msg: &str) -> FleaError {
    FleaError { where_: "undo".into(), path: path_text(path).into(), msg: msg.into() }
}

fn exists() -> String {
    io_message(&ErrorKind::AlreadyExists.into())
}

// The answers of a drive that is there and did not move the item: EEXIST, EACCES, EROFS, ENOSPC and EDQUOT.
fn said_no(msg: &str) -> bool {
    [17, 13, 30, 28, 122].iter().any(|code| io_message(&std::io::Error::from_raw_os_error(*code)) == msg)
}

// A name can hold a line break, and must not start a row that reads like Flea's own text. Sample input: "/a<line feed>b" gives "/a\nb".
fn one_row(path: &Path) -> String {
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let shown = |c: char| if breaks(c) { c.escape_default().to_string() } else { c.to_string() };
    path.display().to_string().chars().map(shown).collect()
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
    if let Some(Step::Moved { from, to, .. }) = steps.last() {
        // An error about the name the failed step went to: the item may have moved before the answer was lost, unless the drive
        // said no to the rename. A "journal" error comes from the look at the item after its rename.
        if error.path == from.to_string_lossy() && (error.where_ == "journal" || !said_no(&error.msg)) {
            places.insert(from);
        }
        // Somebody else's file is there now, and where ours went nobody knows.
        if error.path == to.to_string_lossy() && error.msg == REPLACED {
            places.remove(to);
        }
    }
    let hidden = hidden_names(entry);
    places.retain(|place| hidden.contains(place.as_path()));
    let Some(place) = places.first() else {
        return error;
    };
    // The window shows the lines after the first one in full, for "undo" only. A bulk rename stays in one folder.
    let line = match places.len() {
        1 => one_row(place),
        count => format!("{}* ({count} items)", one_row(&place.with_file_name(TEMP_PREFIX))),
    };
    error.where_ = "undo".into();
    error.msg.push_str(&format!("\nfiles may remain under hidden names:\n{line}"));
    error
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
