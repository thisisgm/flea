use super::{destination, error, source, ItemIdentity, Step};
use crate::backend::iomount::cached_table_for;
use crate::backend::renamecompat::batch::{side_by_side, workers_for};
use crate::backend::undo::{self, Entry};
use crate::error::FleaError;
use std::collections::HashSet;
use std::path::PathBuf;

type Looks = (Option<ItemIdentity>, Option<(PathBuf, ItemIdentity)>);

pub(super) fn looks(
    step: &Step,
    listed: bool,
    staged: bool,
    mounts: &str,
) -> Result<Looks, FleaError> {
    #[cfg(test)]
    let _look = crate::backend::renamecompat::batch::fake::capture();

    let input = match step {
        // A list carries its own sources, and a staged name will only exist during replay.
        _ if listed || staged => None,
        Step::Copied { source, .. } => Some(source.clone()),
        _ => source(step)
            .map(|path| ItemIdentity::inspect_in(path, mounts))
            .transpose()?,
    };
    let parent = destination(step)
        .map(|path| {
            let parent = if listed { Some(path) } else { path.parent() }
                .filter(|p| p.is_absolute())
                .ok_or_else(|| error(path, "the destination has no absolute parent"))?;
            Ok::<_, FleaError>((
                parent.to_path_buf(),
                ItemIdentity::inspect_in(parent, mounts)?,
            ))
        })
        .transpose()?;
    Ok((input, parent))
}

pub(super) fn batch(entry: &Entry, mounts: &str) -> Option<Result<Vec<Looks>, FleaError>> {
    let Step::Moved { from, .. } = entry.steps.first()? else {
        return None;
    };
    let workers = workers_for(from.parent()?, entry.steps.len());
    if workers < 2 || matches!(entry.op.as_str(), "convert" | undo::PASTE_OP) {
        return None;
    }

    let table = cached_table_for(mounts)?;
    let (mut folders, mut produced) = (HashSet::new(), HashSet::new());
    let plan = entry
        .steps
        .iter()
        .map(|step| {
            let Step::Moved { from, to, .. } = step else {
                return None;
            };
            for folder in [from.parent()?, to.parent()?] {
                if folders.insert(folder)
                    && !matches!(
                        table.enclosing_spelled(folder)?.fstype(),
                        "nfs" | "nfs4" | "fuse.sshfs"
                    )
                {
                    return None;
                }
            }
            let staged = produced.remove(from);
            produced.insert(to);
            Some((step, staged))
        })
        .collect::<Option<Vec<_>>>()?;
    let (looks, error) = side_by_side(workers, &plan, |(step, staged)| {
        looks(step, false, *staged, mounts)
    });
    Some(error.map_or(Ok(looks), Err))
}

#[cfg(test)]
#[path = "redocapture_tests.rs"]
mod tests;
