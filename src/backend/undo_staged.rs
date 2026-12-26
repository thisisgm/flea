// Undo of a bulk rename that went through temporary names: nothing moves before every item was seen, and after a failure nothing visible is hidden again.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::{self, batch::RenameBatch, RenameFail};
use crate::backend::{iomount, mountinfo::ByParent};
use crate::error::{from_io, FleaError};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

// What a failed Undo on sshfs leaves unsure: equal files look the same there, and one can have a name that history has for another.
#[derive(Default)]
pub(super) struct Unsure {
    // Names that an older Undo must not take an item from.
    pub(super) names: HashSet<PathBuf>,
    // Something moved, so a Redo of a later step can meet another item too.
    pub(super) redo: bool,
}

fn temporary(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(TEMP_PREFIX.as_bytes()))
}

// Only a rename that finished. An interrupted one starts with hidden files, and the step by step Undo brings back every one it can.
pub(super) fn handles(entry: &Entry) -> bool {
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
    !places.into_iter().any(temporary)
}

// Newest first: where the item is now, where it goes, and what was recorded of it under each of the two names.
fn moves(entry: &Entry) -> impl Iterator<Item = (&Path, &Path, &ItemIdentity, &ItemIdentity)> {
    entry.steps.iter().rev().filter_map(|step| match step {
        Step::Moved {
            from,
            to,
            before,
            after,
            ..
        } => Some((to.as_path(), from.as_path(), after, before)),
        _ => None,
    })
}

fn same(was: &ItemIdentity, now: &ItemIdentity, mounts: &str) -> bool {
    was.same_item(now) || was.renumbered(now, mounts)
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
    #[cfg(test)]
    let current = tests::numbered(path, current);
    if same(expected, &current, mounts) {
        return Ok(current);
    }
    Err(replaced(path))
}

// The second look is for sshfs: when another computer put a file where a folder was, the first one answers an I/O error.
fn look(path: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    #[cfg(test)]
    tests::before_look(path);
    let item = ItemIdentity::inspect_in(path, mounts).or_else(|_| ItemIdentity::inspect_in(path, mounts));
    #[cfg(test)]
    let item = item.map(|item| tests::numbered(path, item));
    item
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

// An item under a hidden name: the visible name it had before, the old name this Undo has for it, and what the server showed after the move.
struct Parked<'a> {
    home: &'a Path,
    // None for an item that somebody else swapped in: the old name belongs to ours.
    old: Option<&'a Path>,
    seen: Option<ItemIdentity>,
}

// The way back after a failure: by a step that refuses a taken name. Where that is a hard link, the hidden name stays, and `twins` says so.
fn back(batch: &RenameBatch, place: &Path, to: &Path, now: &ItemIdentity, twins: &mut Vec<String>) -> Result<bool, FleaError> {
    let done = batch.atomic(place, to, now.can_link(), false)?;
    if done && batch.kept_old_name() {
        twins.push(format!("{} (of {})", place.display(), to.display()));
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
    twins: &mut Vec<String>,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> bool {
    let (Some(seen), Ok(now)) = (seen, look(place, mounts)) else {
        return false;
    };
    if !same(seen, &now, mounts) || !back(batch, place, to, &now, twins).unwrap_or(false) {
        return false;
    }
    if seen.unchanged_for_move(&now)
        && let Ok(last) = look(to, mounts)
        && same(&now, &last, mounts)
    {
        moved(now, last);
    }
    true
}

// Gives hidden items a visible name again and never moves an item that has one. Returns the hidden names that stay in use.
// The name an item just had comes first, then its old one.
fn show_all<'a>(
    batch: &RenameBatch,
    mut parked: BTreeMap<&Path, Parked<'a>>,
    home: &mut HashSet<&'a Path>,
    mounts: &str,
    twins: &mut Vec<String>,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Vec<String> {
    parked.retain(|place, item| {
        let shown = std::iter::once(item.home)
            .chain(item.old)
            .find(|to| show(batch, place, to, &item.seen, mounts, twins, moved));
        home.extend(shown.filter(|to| item.old == Some(*to)));
        shown.is_none()
    });
    parked.keys().map(|place| place.display().to_string()).collect()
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
    unsure: &mut Unsure,
) -> Result<(), FleaError> {
    let (mut home, mut started) = (HashSet::new(), false);
    let result = put_back(entry, mounts, moved, &mut home, &mut started);
    if result.is_err() {
        for (now, old, ..) in moves(entry).filter(|(_, _, after, _)| after.on_sshfs(mounts)) {
            unsure.redo = started;
            unsure.names.extend([now, old].into_iter().filter(|name| !home.contains(name)).map(Path::to_path_buf));
        }
    }
    result
}

// `home` gets every old name that has its own item again, and `started` says that the first look found nothing wrong.
fn put_back<'a>(
    entry: &'a Entry,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
    home: &mut HashSet<&'a Path>,
    started: &mut bool,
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
    *started = true;

    let batch = RenameBatch::keeping_old_names();
    let mut twins = Vec::new();
    let mut parked = BTreeMap::new();
    let mut failed = None;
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
            // mergerfs gives a folder a new inode number for each name, so what was recorded under this name counts too.
            Ok(now) if renamed && !same(&current, &now, mounts) && !same(before, &now, mounts) => {
                (Some(now), Some(replaced(source)))
            }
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
            if wrong.is_none() {
                home.insert(dest);
            }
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
    if temporary(Path::new(&error.path)) {
        error.msg = format!("{} ({})", error.msg, error.path);
    }
    let left = show_all(&batch, parked, home, mounts, &mut twins, moved);
    if !left.is_empty() {
        error.msg.push_str(&format!("; staged files remain under {}", left.join(", ")));
    }
    if !twins.is_empty() {
        error.msg.push_str(&format!("; hidden second names of files that are back also remain, not copies: {}", twins.join(", ")));
    }
    Err(error)
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
