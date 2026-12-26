// Undo of a bulk rename that went through temporary names: nothing moves before every item was seen, and after a failure nothing visible is hidden again.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::{self, batch::RenameBatch, RenameFail};
use crate::backend::{iomount, mountinfo::ByParent};
use crate::error::{from_io, FleaError};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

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

// Newest first: where the item is now, where it goes, and what it was.
fn moves(entry: &Entry) -> impl Iterator<Item = (&Path, &Path, &ItemIdentity)> {
    entry.steps.iter().rev().filter_map(|step| match step {
        Step::Moved {
            from, to, after, ..
        } => Some((to.as_path(), from.as_path(), after)),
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
    if same(expected, &current, mounts) {
        return Ok(current);
    }
    Err(replaced(path))
}

// The second look is for sshfs: when another computer put a file where a folder was, the first one answers an I/O error.
fn look(path: &Path, mounts: &str) -> Result<ItemIdentity, FleaError> {
    ItemIdentity::inspect_in(path, mounts).or_else(|_| ItemIdentity::inspect_in(path, mounts))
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

// Only by steps that never replace what somebody else put there. false: the name is taken, or this mount has no such step.
fn rename_to_free(
    batch: &RenameBatch,
    from: &Path,
    to: &Path,
    item: &ItemIdentity,
) -> Result<bool, FleaError> {
    if batch.atomic(from, to, item.can_link(), false)? {
        return Ok(true);
    }
    // A folder may replace an empty folder, so an empty one made here holds the name for it.
    if !item.is_dir() || std::fs::create_dir(to).is_err() {
        return Ok(false);
    }
    let moved = std::fs::rename(from, to);
    if moved.is_err() && from.symlink_metadata().is_ok() {
        let _ = std::fs::remove_dir(to);
    }
    Ok(moved.is_ok())
}

// An item this Undo has moved: where it was before, and what the server showed under its new name.
struct Landed<'a> {
    home: &'a Path,
    seen: Option<ItemIdentity>,
}

// Moves only what this Undo itself put there, only onto a free name, and only after the server answered a look.
fn take_back(
    batch: &RenameBatch,
    place: &Path,
    item: &Landed,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> bool {
    let (Some(seen), Ok(now)) = (&item.seen, look(place, mounts)) else {
        return false;
    };
    if !same(seen, &now, mounts) {
        return false;
    }
    let back = rename_to_free(batch, place, item.home, &now).unwrap_or(false);
    if back
        && seen.unchanged_for_move(&now)
        && let Ok(last) = look(item.home, mounts)
    {
        moved(now, last);
    }
    back
}

// Puts one item back. When another one already returned to its old name, that one goes back first, so nothing visible needs a hidden name.
fn put_back<'a>(
    start: &'a Path,
    live: &mut BTreeMap<&'a Path, Landed<'a>>,
    batch: &RenameBatch,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) {
    let mut chain = Vec::new();
    let mut place = start;
    while let Some(item) = live.get(place) {
        chain.push(place);
        place = item.home;
    }
    while let Some(place) = chain.pop() {
        if !take_back(batch, place, &live[place], mounts, moved) {
            return;
        }
        live.remove(place);
    }
}

// Every item that is there now, before the first move. The names between two moves of this Undo do not exist yet.
fn check_all(entry: &Entry, hidden: &HashSet<&Path>, mounts: &str) -> Result<(), FleaError> {
    let mut parents = iomount::cached_table_for(mounts).map(ByParent::new);
    for (source, _, after) in moves(entry).filter(|(source, ..)| !hidden.contains(source)) {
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
    let mut hidden = HashSet::new();
    for (source, dest, _) in moves(entry) {
        if dests.contains(source) {
            hidden.insert(source);
        }
        dests.insert(dest);
    }
    check_all(entry, &hidden, mounts)?;

    let batch = RenameBatch::default();
    let mut live = BTreeMap::new();
    let mut failed = None;
    // Every move out of a temporary name comes after all the others, so a failure there does not stop the rest of them.
    let mut leaving = false;
    for (source, dest, after) in moves(entry) {
        leaving = hidden.contains(source);
        let step = checked(source, after, mounts, false).and_then(|current| {
            let renamed = match failed {
                None => rename(source, dest)?,
                // After a failure somebody else is at work here, so the rest only takes names that are free for certain.
                Some(_) if rename_to_free(&batch, source, dest, &current)? => true,
                Some(_) => return Err(replaced(source)),
            };
            Ok((renamed, current))
        });
        let (renamed, current) = match step {
            Ok(done) => done,
            Err(error) => {
                failed.get_or_insert(error);
                if leaving {
                    continue;
                }
                break;
            }
        };
        let home = live.remove(source).map_or(source, |item: Landed| item.home);
        let rebase = after.unchanged_for_move(&current);
        if leaving && renamed && !rebase {
            live.insert(dest, Landed { home, seen: Some(current) });
            continue;
        }
        let (seen, wrong) = match look(dest, mounts) {
            Ok(now) if renamed && !same(&current, &now, mounts) => {
                (Some(now), Some(replaced(source)))
            }
            Ok(now) => {
                if rebase {
                    moved(current, now.clone());
                }
                (Some(now), None)
            }
            // The item has its old name again, so only an item on its way needs the answer.
            Err(error) => (None, (!leaving).then_some(error)),
        };
        live.insert(dest, Landed { home, seen });
        if let Some(error) = wrong {
            failed.get_or_insert(error);
            if !leaving {
                break;
            }
        }
    }
    let Some(mut error) = failed else {
        return Ok(());
    };
    if temporary(Path::new(&error.path)) {
        error.msg = format!("{} ({})", error.msg, error.path);
    }
    let places: Vec<&Path> = live.keys().copied().collect();
    for place in places {
        if !leaving || hidden.contains(place) {
            put_back(place, &mut live, &batch, mounts, moved);
        }
    }
    let parked: Vec<_> = live
        .keys()
        .filter(|place| hidden.contains(*place))
        .map(|place| place.display().to_string())
        .collect();
    if !parked.is_empty() {
        error.msg.push_str(&format!("; staged files remain under {}", parked.join(", ")));
    }
    Err(error)
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
