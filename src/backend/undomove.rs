use crate::backend::opsreq::destdir;
use crate::backend::iomount::{cached_table_for, call_nofollow};
use crate::backend::mountinfo::MountTable;
use crate::backend::movebatch::undo_batch::{inspect_move, UndoBatch};
use crate::backend::renamecompat::batch::{leaf_key, side_by_side, workers_for, RenameBatch};
use crate::backend::undo::{ItemIdentity, Step};
use crate::error::FleaError;
use std::collections::BTreeSet;
use std::path::{Component, Path};

struct Move<'a> {
    from: &'a Path,
    to: &'a Path,
    after: &'a ItemIdentity,
}

fn plan<'a>(steps: &'a [Step], mounts: &str) -> Option<(usize, Vec<Move<'a>>)> {
    if steps.len() < 2 {
        return None;
    }
    let snapshot;
    let parsed;
    let table = if let Some(table) = cached_table_for(mounts) {
        snapshot = table;
        &*snapshot
    } else {
        parsed = MountTable::parse_shared(mounts.into());
        &parsed
    };
    let Step::Moved { to, .. } = steps.last()? else {
        return None;
    };
    let owner = table.enclosing_raw(to)?;
    if !matches!(owner.fstype(), "nfs" | "nfs4" | "fuse.sshfs") {
        return None;
    }

    let mut moves = Vec::with_capacity(steps.len());
    let mut names = BTreeSet::new();
    let mut parents = BTreeSet::new();
    for step in steps.iter().rev() {
        let Step::Moved {
            from, to, after, ..
        } = step
        else {
            return None;
        };
        for path in [from, to] {
            if destdir::is_held(path) || table.enclosing_raw(path)?.mount() != owner.mount() {
                return None;
            }
            let relative = path.strip_prefix(owner.mount()).ok()?;
            let key = relative
                .components()
                .map(|part| match part {
                    Component::Normal(name) => leaf_key(Path::new(name)),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            if key.is_empty() || !names.insert(key) {
                return None;
            }
            parents.insert(path.parent()?);
        }
        moves.push(Move { from, to, after });
    }
    if names
        .iter()
        .zip(names.iter().skip(1))
        .any(|(a, b)| b.starts_with(a))
    {
        return None;
    }
    // A parent symlink can alias another item or hide a nested mount.
    let mut checked = BTreeSet::new();
    for parent in parents {
        for dir in parent.ancestors().take_while(|dir| *dir != owner.mount()) {
            if !checked.insert(dir) {
                break;
            }
            let owned = dir.to_path_buf();
            if !call_nofollow(dir, mounts, "journal", move || {
                owned.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            })
            .ok()?
            {
                return None;
            }
        }
    }
    Some((workers_for(owner.mount(), steps.len()), moves))
}

type Change = Option<(ItemIdentity, ItemIdentity)>;

enum Moved {
    Landed(Change),
    Serial,
}

impl Move<'_> {
    fn try_move(&self, batch: &RenameBatch, mounts: &str, first: bool) -> Result<Moved, FleaError> {
        let (current, links) = inspect_move(self.to, self.after, mounts)?;
        if links != 1 || !current.can_link() {
            return Ok(Moved::Serial);
        }
        let landed = if first {
            batch.rename(self.to, self.from, true).map(|()| true)?
        } else {
            batch.atomic(self.to, self.from, true, false)?
        };
        if !landed {
            return Ok(Moved::Serial);
        }
        let change = if self.after.unchanged_for_move(&current) {
            Some((current, ItemIdentity::inspect_in(self.from, mounts)?))
        } else {
            None
        };
        Ok(Moved::Landed(change))
    }
}

pub(super) fn try_reverse(
    steps: &[Step],
    mounts: &str,
    serial: &mut UndoBatch,
    on_moved: &mut impl FnMut(ItemIdentity, ItemIdentity),
) -> Option<Result<(), FleaError>> {
    let (workers, moves) = plan(steps, mounts)?;
    let batch = RenameBatch::default();
    let mut publish = |item: &Move<'_>, outcome| match outcome {
        Moved::Landed(change) => {
            if let Some((old, new)) = change {
                on_moved(old, new);
            }
            Ok(())
        }
        Moved::Serial => {
            serial.move_step(item.from, item.to, item.after, mounts, on_moved)?;
            serial.flush(mounts, on_moved)
        }
    };
    Some((|| {
        publish(&moves[0], moves[0].try_move(&batch, mounts, true)?)?;
        // Joining each group bounds how far past a slow failure a faster item can land.
        for group in moves[1..].chunks(workers) {
            let queue: Vec<_> = group.iter().enumerate().collect();
            let (done, mut failure) = side_by_side(workers, &queue, |&(index, item)| {
                item.try_move(&batch, mounts, false)
                    .map(|outcome| (index, item, outcome))
                    .map_err(|error| (index, error))
            });
            for (index, item, outcome) in done {
                if matches!(outcome, Moved::Serial)
                    && failure.as_ref().is_some_and(|(failed, _)| index >= *failed)
                {
                    continue;
                }
                if let Err(error) = publish(item, outcome) {
                    failure = Some((index, error));
                }
            }
            if let Some((_, error)) = failure {
                return Err(error);
            }
        }
        Ok(())
    })())
}
