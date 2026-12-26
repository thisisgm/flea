// Bulk rename's two-phase journal needs a preflight and take-back when an undo fails partway.
use super::{Entry, ItemIdentity, Step};
use crate::backend::bulkrename::TEMP_PREFIX;
use crate::backend::renamecompat::{self, RenameFail};
use crate::backend::{iomount, mountinfo::ByParent};
use crate::error::{from_io, FleaError};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

fn temporary(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(TEMP_PREFIX.as_bytes()))
}

pub(super) fn handles(entry: &Entry) -> bool {
    entry.op == "bulkrename"
        && moves(entry).any(|(source, dest, _)| temporary(source) || temporary(dest))
        && moves(entry).count() == entry.steps.len()
}

fn moves(entry: &Entry) -> impl Iterator<Item = (&Path, &Path, &ItemIdentity)> {
    entry.steps.iter().rev().filter_map(|step| match step {
        Step::Moved {
            from, to, after, ..
        } => Some((to.as_path(), from.as_path(), after)),
        _ => None,
    })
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
            .map_err(|e| from_io("journal", &path.to_string_lossy(), &e))?;
        ItemIdentity::record(&meta)
    } else {
        ItemIdentity::inspect_in(path, mounts)?
    };
    if expected.same_item(&current) || expected.renumbered(&current, mounts) {
        return Ok(current);
    }
    Err(FleaError {
        where_: "undo".into(),
        path: path.to_string_lossy().into_owned(),
        msg: "the moved item was replaced, so undo left it in place".into(),
    })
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

type Landed<'a> = (&'a Path, &'a Path, ItemIdentity);

pub(super) fn run(
    entry: &Entry,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Result<(), FleaError> {
    let mut parents = iomount::cached_table_for(mounts).map(ByParent::new);
    let mut produced = HashSet::new();
    for (source, dest, after) in moves(entry) {
        if !produced.remove(source) {
            let class = parents.as_mut().map(|p| p.classify_nofollow(source));
            checked(source, after, mounts, matches!(class, Some((_, false))))?;
        }
        produced.insert(dest);
    }
    drop(produced);

    let mut landed = Vec::with_capacity(entry.steps.len());
    let result = (|| {
        for (source, dest, after) in moves(entry) {
            let current = checked(source, after, mounts, false)?;
            let rebase = after.unchanged_for_move(&current);
            let renamed = rename(source, dest)?;
            let saved = landed.push_mut((source, dest, current.clone()));
            if rebase || !renamed {
                saved.2 = ItemIdentity::inspect_in(dest, mounts)?;
            }
            if rebase {
                moved(current, saved.2.clone());
            }
        }
        Ok(())
    })();
    result.map_err(|mut error: FleaError| {
        if temporary(Path::new(&error.path)) {
            error.msg = format!("{} ({})", error.msg, error.path);
        }
        rollback(landed, mounts, moved, &mut error);
        error
    })
}

fn rollback(
    landed: Vec<Landed<'_>>,
    mounts: &str,
    moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
    error: &mut FleaError,
) {
    let mut live = BTreeMap::new();
    for (source, dest, identity) in &landed {
        live.remove(source);
        live.insert(*dest, identity.clone());
    }
    for (source, dest, _) in landed.into_iter().rev() {
        let Some(expected) = live.get(dest).cloned() else { continue };
        let current = checked(dest, &expected, mounts, false).ok();
        // Only this Undo puts an item under its temporary name, so that one goes back whatever it turned out to be.
        if (current.is_none() && !temporary(dest)) || rename(dest, source).is_err() {
            continue;
        }
        let was = current.as_ref().unwrap_or(&expected);
        let now = ItemIdentity::inspect_in(source, mounts).unwrap_or_else(|_| was.clone());
        live.remove(dest);
        live.insert(source, now.clone());
        if let Some(current) = current.filter(|current| expected.unchanged_for_move(current)) {
            moved(current, now);
        }
    }
    let parked: Vec<_> = live
        .keys()
        .filter(|path| temporary(path))
        .map(|path| path.display().to_string())
        .collect();
    if !parked.is_empty() {
        error.msg.push_str(&format!(
            "; staged files remain under {}",
            parked.join(", ")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    // sshfs can show the old item until the move, so somebody else's file may be what landed under the temporary name.
    #[test]
    fn rollback_returns_whatever_landed_under_a_temporary_name() {
        let dir = TestDir::new("undo-staged-landed");
        let other = dir.file("other", "old");
        let expected = ItemIdentity::record(&other.symlink_metadata().unwrap());
        let shown = dir.path().join("a");
        let temp = dir.path().join(format!("{TEMP_PREFIX}1-0-1"));
        std::fs::write(&temp, "theirs, longer").unwrap();
        let mut error = crate::backend::undo::err("no");
        let mut moved = |_, _| panic!("not the same item");
        rollback(vec![(&shown, &temp, expected)], "", &mut moved, &mut error);
        assert_eq!(std::fs::read_to_string(&shown).unwrap(), "theirs, longer");
        assert!(!temp.exists());
        assert_eq!(error.msg, "no");
    }
}
