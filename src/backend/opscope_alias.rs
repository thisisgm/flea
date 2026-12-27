// One btrfs shown at two mount points: a path below one is the same folder as a path below the other.
// Ids match within one mount, so only an action and a job that reach the two sides of a pair are in doubt.
use super::{Act, Place};
use crate::backend::mountinfo::MountTable;
use std::path::Path;

pub(super) type Pairs<'a> = Vec<(&'a Path, &'a Path)>;

pub(super) fn meets(pairs: &Pairs<'_>, act: &Act, place: &Place, group: Option<&[&Path]>, table: &MountTable) -> bool {
    let (Place::Local(_, job, _), false) = (place, pairs.is_empty()) else {
        return false;
    };
    let on = |dir: &Path, mount: &Path| table.enclosing_raw(dir).is_none_or(|e| e.mount() == mount);
    let acts = |mount: &Path| {
        act.local.as_ref().is_some_and(|(_, dir, _)| on(dir, mount))
            || mount.ancestors().any(|at| act.touched.contains(at))
    };
    // A whole target folder may be filled, and a source is read with every mount below it.
    let jobs = |mount: &Path| {
        on(job, mount)
            || mount.strip_prefix(job).is_ok_and(|below| {
                let first = below.components().next().map(|c| c.as_os_str());
                group.is_none_or(|items| items.iter().any(|item| item.file_name() == first))
            })
    };
    pairs.iter().any(|(a, b)| (acts(a) && jobs(b)) || (acts(b) && jobs(a)))
}
