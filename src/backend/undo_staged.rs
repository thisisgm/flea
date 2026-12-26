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
    #[cfg(test)]
    tests::before_look(path);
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

// An item under a hidden name: the visible name it had before, and what the server showed after the move.
struct Parked<'a> {
    home: &'a Path,
    seen: Option<ItemIdentity>,
}

// Moves only what this Undo itself hid, only onto a free name, and only after the server answered a look.
fn show(
    batch: &RenameBatch,
    place: &Path,
    to: &Path,
    seen: &Option<ItemIdentity>,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> bool {
    let (Some(seen), Ok(now)) = (seen, look(place, mounts)) else {
        return false;
    };
    if !same(seen, &now, mounts) || !rename_to_free(batch, place, to, &now).unwrap_or(false) {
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
// The former name comes first. The old one is left when somebody took that, unless this Undo has tried it already.
fn show_all(
    parked: BTreeMap<&Path, Parked>,
    onward: &BTreeMap<&Path, &Path>,
    leaving: bool,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Vec<String> {
    let batch = RenameBatch::default();
    let mut left = Vec::new();
    for (place, item) in parked {
        if !show(&batch, place, item.home, &item.seen, mounts, moved)
            && (leaving || !show(&batch, place, onward[place], &item.seen, mounts, moved))
        {
            left.push(place.display().to_string());
        }
    }
    left
}

// Every item that is there now, before the first move. The names between two moves of this Undo do not exist yet.
fn check_all(entry: &Entry, onward: &BTreeMap<&Path, &Path>, mounts: &str) -> Result<(), FleaError> {
    let mut parents = iomount::cached_table_for(mounts).map(ByParent::new);
    for (source, _, after) in moves(entry).filter(|(source, ..)| !onward.contains_key(source)) {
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
    // Every hidden name on the way, and the old name its item goes to from there.
    let mut onward = BTreeMap::new();
    for (source, dest, _) in moves(entry) {
        if dests.contains(source) {
            onward.insert(source, dest);
        }
        dests.insert(dest);
    }
    check_all(entry, &onward, mounts)?;

    let batch = RenameBatch::default();
    let mut parked = BTreeMap::new();
    let mut failed = None;
    // Every move out of a temporary name comes after all the others, so a failure there does not stop the rest of them.
    let mut leaving = false;
    for (source, dest, after) in moves(entry) {
        leaving = onward.contains_key(source);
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
        parked.remove(source);
        let hides = onward.contains_key(dest);
        let rebase = after.unchanged_for_move(&current);
        if !hides && !rebase {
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
            Err(error) => (None, Some(error)),
        };
        // An item that has its old name again is done. A different one there is a newer file of somebody else, and it stays.
        if !hides {
            continue;
        }
        parked.insert(dest, Parked { home: source, seen });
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
    let left = show_all(parked, &onward, leaving, mounts, moved);
    if !left.is_empty() {
        error.msg.push_str(&format!("; staged files remain under {}", left.join(", ")));
    }
    Err(error)
}

#[cfg(test)]
#[path = "undo_staged_tests.rs"]
mod tests;
