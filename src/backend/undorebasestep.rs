// Per-step identity rebasing for undo and replay-order redo entries.
use super::RebaseMap;
use crate::backend::undo::{ItemIdentity, Step};
use std::path::{Path, PathBuf};

fn step_source(step: &Step) -> Option<&Path> {
    match step {
        Step::Moved { from, .. } | Step::Copied { from, .. } | Step::Tags { path: from, .. } => {
            Some(from)
        }
        Step::Linked { source, .. } => Some(source),
        Step::Trashed(entry) => Some(&entry.original),
        _ => None,
    }
}

// Every identity field a step carries goes through one function, so no walk can miss a kind.
pub(crate) fn rebase_step(step: &mut Step, change: &mut impl FnMut(&mut ItemIdentity)) {
    rebase_step_at(step, &mut |_, identity| change(identity));
}

fn rebase_step_at(step: &mut Step, change: &mut impl FnMut(Option<&Path>, &mut ItemIdentity)) {
    #[cfg(test)]
    crate::backend::undoprobe::visit();
    match step {
        Step::Moved {
            from,
            to,
            before,
            after,
            ..
        } => {
            change(Some(from.as_path()), before);
            change(Some(to.as_path()), after);
        }
        Step::Copied {
            from,
            to,
            source,
            created,
            manifest,
            ..
        } => {
            change(Some(from.as_path()), source);
            if !created.is_dir() {
                change(Some(to.as_path()), created);
            } else {
                let mut renamed = created.clone();
                change(Some(to.as_path()), &mut renamed);
                if renamed != *created
                    && created.same_item(&renamed)
                    && manifest.as_ref().is_some_and(|handle| handle.has_records())
                {
                    *created = renamed;
                }
            }
        }
        Step::MadeFile { path, identity }
        | Step::MadeDir { path, identity }
        | Step::Linked { path, identity, .. } => {
            change(Some(path.as_path()), identity);
        }
        Step::Trashed(entry) => {
            if let Some(folder) = &mut entry.folder {
                change(entry.original.parent(), folder);
            }
        }
        _ => {}
    }
}

// Rebases one pending redo step in execution order, transferring and expiring path ownership as steps replay.
pub(crate) fn rebase_replay_step(
    step: &mut Step,
    input: Option<&mut ItemIdentity>,
    parent: Option<&mut (PathBuf, ItemIdentity)>,
    folder: Option<&mut ItemIdentity>,
    map: &mut RebaseMap,
) -> Result<(), ()> {
    if crate::backend::undo::list::is_list(step) {
        #[cfg(test)]
        crate::backend::undoprobe::visit();
        if let Some((path, identity)) = parent {
            map.redo_item_at(Some(path.as_path()), identity);
        }
        if map.rebases_lists() && crate::backend::undo::list::rebase_list_step(step, map).is_err() {
            map.mark_list_failed(crate::backend::undo::list::nonce_of(step));
            return Err(());
        }
        return Ok(());
    }
    if let Some(identity) = input {
        if identity.is_dir() && matches!(step, Step::Linked { .. }) {
            map.redo_item_at(step_source(step), identity);
        } else {
            map.redo_moved_at(step_source(step), identity);
        }
    }
    if let Some((path, identity)) = parent {
        map.redo_item_at(Some(path.as_path()), identity);
    }
    if let Some(identity) = folder {
        let path = match step {
            Step::Linked { path, .. } => path.parent(),
            _ => None,
        };
        map.redo_folder_at(path, identity);
    }
    if let Step::Moved {
        from,
        to,
        before,
        after,
        ..
    } = step
    {
        #[cfg(test)]
        crate::backend::undoprobe::visit();
        map.redo_moved_at(Some(from.as_path()), before);
        map.move_path(from, to);
        map.redo_moved_at(Some(to.as_path()), after);
    } else {
        rebase_step_at(step, &mut |path, identity| {
            map.redo_moved_at(path, identity);
        });
        match step {
            Step::Copied { from, to, .. } => map.copy_path(from, to),
            Step::Linked {
                path, source, kind, ..
            } => map.record_link(path, source, kind),
            Step::MadeFile { path, .. }
            | Step::MadeDir { path, .. }
            | Step::RemovedEmptyDir { path, .. } => map.expire_path(path),
            Step::Trashed(entry) => map.expire_subtree(&entry.original),
            _ => {}
        }
    }
    Ok(())
}
