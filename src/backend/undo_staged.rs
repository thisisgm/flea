// Undo of a bulk rename that went through temporary names: nothing moves before every item was seen, and after a failure nothing visible is hidden again.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::{self, batch::RenameBatch, RenameFail};
use crate::backend::{iomount, mountinfo::ByParent};
use crate::error::{from_io, io_message, FleaError};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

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

fn replaced(path: &Path) -> FleaError {
    FleaError {
        where_: "undo".into(),
        path: path.display().to_string(),
        msg: "the moved item was replaced, so undo left it in place".into(),
    }
}

fn checked(
    path: &Path,
    expected: &ItemIdentity,
    mounts: &str,
    local: bool,
) -> Result<ItemIdentity, FleaError> {
    let current = if local {
        let meta = path
            .symlink_metadata()
            .map_err(|e| from_io("journal", &path.display().to_string(), &e))?;
        ItemIdentity::record(&meta)
    } else {
        ItemIdentity::inspect_in(path, mounts)?
    };
    if expected.same_item(&current) {
        return Ok(current);
    }
    Err(replaced(path))
}

// Asked twice, because after a move a single failed answer would leave a file under a hidden name.
fn look(path: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    ask(path, mounts).or_else(|_| ask(path, mounts))
}

fn ask(path: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    #[cfg(test)]
    tests::before_look(path)?;
    ItemIdentity::inspect_in(path, mounts)
}

fn rename(from: &Path, to: &Path) -> Result<bool, FleaError> {
    match renamecompat::try_rename_noreplace(from, to) {
        Ok(()) => Ok(true),
        Err(RenameFail::Hard(e)) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            Err(from_io("rename", &to.to_string_lossy(), &e))
        }
        Err(_) => renamecompat::rename_path(from, to).map(|()| false),
    }
}

// A hidden name that stays, and how a message says it.
type Hidden = (PathBuf, String);

const LEFT: &str = "files may remain under hidden names";

fn hidden(place: &Path) -> Hidden {
    (place.to_path_buf(), place.display().to_string())
}

// An item under a hidden name: the visible name it had before, the old name this Undo has for it, and what the server showed after the move.
struct Parked<'a> {
    home: &'a Path,
    // None for an item that somebody else swapped in: the old name belongs to ours.
    old: Option<&'a Path>,
    seen: Option<ItemIdentity>,
}

// The way back after a failure: by a step that refuses a taken name. Where that is a hard link, the hidden name stays, and `twins` says so.
fn back(batch: &RenameBatch, place: &Path, to: &Path, now: &ItemIdentity, twins: &mut Vec<Hidden>) -> Result<bool, FleaError> {
    #[cfg(test)]
    tests::somebody_acts(to);
    let done = batch.atomic(place, to, now.can_link(), false)?;
    if done && batch.kept_old_name() {
        twins.push((place.to_path_buf(), format!("{} (of {})", place.display(), to.display())));
    }
    Ok(done)
}

// Moves only what this Undo itself hid, only after the server answered a look, and only by a step that refuses a taken name.
// Many shares have no such step for a folder, so a folder stays hidden there.
fn show(
    batch: &RenameBatch,
    place: &Path,
    to: &Path,
    seen: &Option<ItemIdentity>,
    mounts: &str,
    twins: &mut Vec<Hidden>,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> bool {
    let (Some(seen), Ok(now)) = (seen, look(place, mounts)) else {
        return false;
    };
    if !seen.same_item(&now) || !back(batch, place, to, &now, twins).unwrap_or(false) {
        return false;
    }
    match look(to, mounts) {
        // Somebody else swapped their file in between the look and the move, so it goes back. A link moved nothing.
        Ok(last) if !now.same_item(&last) && !batch.kept_old_name() => {
            let _ = back(batch, to, place, &last, twins);
            return false;
        }
        Ok(last) if now.same_item(&last) && seen.unchanged_for_move(&now) => moved(now, last),
        _ => {}
    }
    true
}

// Gives hidden items a visible name again and never moves an item that has one. Returns the hidden names that stay in use.
// The name an item just had comes first, then its old one.
fn show_all(
    batch: &RenameBatch,
    mut parked: BTreeMap<&Path, Parked>,
    mounts: &str,
    twins: &mut Vec<Hidden>,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Vec<Hidden> {
    parked.retain(|place, item| {
        !std::iter::once(item.home)
            .chain(item.old)
            .any(|to| show(batch, place, to, &item.seen, mounts, twins, moved))
    });
    parked.keys().map(|place| hidden(place)).collect()
}

// Every item that is there now, before the first move. The names between two moves of this Undo do not exist yet.
fn check_all(entry: &Entry, onward: &BTreeMap<&Path, &Path>, mounts: &str) -> Result<(), FleaError> {
    let mut parents = iomount::cached_table_for(mounts).map(ByParent::new);
    for (source, _, after, _) in moves(entry).filter(|(source, ..)| !onward.contains_key(source)) {
        let class = parents.as_mut().map(|p| p.classify_nofollow(source));
        checked(source, after, mounts, matches!(class, Some((_, false))))?;
    }
    Ok(())
}

pub(super) fn run(
    entry: &Entry,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Result<(), FleaError> {
    let mut dests = HashSet::new();
    // For a hidden name: the old name its item goes to from there.
    let mut onward = BTreeMap::new();
    for (source, dest, ..) in moves(entry) {
        if dests.contains(source) {
            onward.insert(source, dest);
        }
        dests.insert(dest);
    }
    check_all(entry, &onward, mounts)?;

    let batch = RenameBatch::keeping_old_names();
    let mut twins = Vec::new();
    let mut parked = BTreeMap::new();
    let mut failed = None;
    let mut halfway = None;
    for (source, dest, after, before) in moves(entry) {
        let step = checked(source, after, mounts, false).and_then(|current| {
            let renamed = match failed {
                None => rename(source, dest)?,
                // After a failure somebody else is at work here, so the rest only takes names that are free for certain.
                Some(_) if back(&batch, source, dest, &current, &mut twins)? => true,
                Some(_) => return Err(replaced(source)),
            };
            Ok((renamed, current))
        });
        let (renamed, current) = match step {
            Ok(done) => done,
            Err(error) => {
                if failed.is_none() {
                    halfway = Some((dest, before));
                }
                failed.get_or_insert(error);
                // Every move out of a temporary name comes after all the others, so a failure there does not stop the rest of them.
                if onward.contains_key(source) {
                    continue;
                }
                break;
            }
        };
        parked.remove(source);
        let (seen, wrong) = match look(dest, mounts) {
            Ok(now) if renamed && !current.same_item(&now) => (Some(now), Some(replaced(source))),
            Ok(now) => {
                if after.unchanged_for_move(&current) {
                    moved(current, now.clone());
                }
                (Some(now), None)
            }
            Err(error) => (None, Some(error)),
        };
        // An item that has its old name again is done. A different one there is a newer file of somebody else, and it stays.
        let Some(old) = onward.get(dest) else {
            continue;
        };
        let old = wrong.is_none().then_some(*old);
        parked.insert(dest, Parked { home: source, old, seen });
        if wrong.is_some() {
            failed = wrong;
            break;
        }
    }
    let Some(mut error) = failed else {
        return Ok(());
    };
    let mut left = show_all(&batch, parked, mounts, &mut twins, moved);
    left.extend(halfway.filter(|(place, item)| may_hide(place, item, mounts)).map(|(place, _)| hidden(place)));
    say_all(&mut error, &left, &twins);
    Err(error)
}

// A step that failed may have moved its item before the answer was lost. A drive that gives no answer now does not say no.
fn may_hide(place: &Path, item: &ItemIdentity, mounts: &str) -> bool {
    temporary(place)
        && match ask(place, mounts) {
            Ok(now) => item.same_item(&now) || item.renumbered(&now, mounts),
            Err(error) => !missing(&error),
        }
}

fn missing(error: &FleaError) -> bool {
    error.msg == io_message(&std::io::ErrorKind::NotFound.into())
}

fn say_all(error: &mut FleaError, left: &[Hidden], twins: &[Hidden]) {
    // A server that lost the answer can show the old state for a while, so the name is given although nothing seems to be there.
    let place = PathBuf::from(&error.path);
    if temporary(&place) && !missing(error) && left.iter().all(|(known, _)| *known != place) {
        say(error, "stopped at the hidden name", &[hidden(&place)]);
    }
    say(error, LEFT, left);
    say(error, "hidden second names of files that are back remain, not copies", twins);
}

// One line for each folder. The window cuts a long first line and shows the lines after it in full, for "undo" only.
fn say(error: &mut FleaError, what: &str, names: &[Hidden]) {
    let mut folders: BTreeMap<Option<&Path>, Vec<&str>> = BTreeMap::new();
    for (place, line) in names {
        folders.entry(place.parent()).or_default().push(line);
    }
    if folders.is_empty() {
        return;
    }
    error.where_ = "undo".into();
    error.msg.push_str(&format!("\n{what}:"));
    for (folder, lines) in folders {
        error.msg.push_str(&match (folder, lines.as_slice()) {
            (Some(folder), [_, _, ..]) => format!("\n{}* ({} items)", folder.join(TEMP_PREFIX).display(), lines.len()),
            _ => format!("\n{}", lines.join("\n")),
        });
    }
}

// For a bulk rename that keeps the step by step Undo: a failure after `done` steps can leave files hidden.
// What the steps left tells the names. The drive may be gone by now, so only the name the failed step went to is asked for.
pub(super) fn name_hidden(entry: &Entry, done: usize, mounts: &str, mut error: FleaError) -> FleaError {
    let steps = &entry.steps[..entry.steps.len().saturating_sub(done)];
    let mut places = BTreeSet::new();
    for step in steps {
        if let Step::Moved { from, to, .. } = step {
            places.remove(from);
            places.insert(to);
        }
    }
    if let Some(Step::Moved { from, before, .. }) = steps.last()
        && may_hide(from, before, mounts)
    {
        places.insert(from);
    }
    let left: Vec<_> = places.into_iter().filter(|place| temporary(place)).map(|place| hidden(place)).collect();
    if entry.op == "bulkrename" {
        say_all(&mut error, &left, &[]);
    }
    error
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
