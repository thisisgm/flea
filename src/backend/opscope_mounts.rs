use super::walk::{norm_name, Local, Remote, RemoteKey};
use super::Act;
use crate::backend::mountinfo::{MountRef, MountTable};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub(super) enum Coverage<'a> {
    Tree,
    Selected(&'a [&'a Path]),
    TransferTarget(&'a [PathBuf]),
}

impl<'a> Coverage<'a> {
    pub(super) fn group(self) -> Option<&'a [&'a Path]> {
        match self {
            Self::Selected(sources) => Some(sources),
            Self::Tree | Self::TransferTarget(_) => None,
        }
    }
}

pub(super) fn conflicts(
    table: &MountTable,
    action: &Act<'_>,
    job: &Local<'_>,
    coverage: Coverage<'_>,
    hit: &impl Fn(&OsStr) -> bool,
    nested: &[Nested<'_>],
) -> bool {
    if let Some(local) = &action.local {
        if !local.mount.same_mount(job.mount)
            && (local.mount.scope_can_project() || job.mount.scope_can_project())
        {
            return true;
        }
        if local.mount.can_alias(job.mount)
            && direct_conflict(local, job.mount, &job.canon, coverage.group(), hit)
        {
            return true;
        }
    } else if job.mount.scope_can_project() {
        return true;
    }

    nested_conflict(
        table, job.mount, &job.canon, coverage, action.local.as_ref().map(|local| local.mount), nested,
    )
}

pub(super) struct Nested<'a> {
    mount: MountRef<'a>,
    parent: MountRef<'a>,
    affects_action: bool,
}

pub(super) fn nested_mounts<'a>(
    table: &'a MountTable,
    action: &Act<'_>,
    hit: &impl Fn(&OsStr) -> bool,
) -> Vec<Nested<'a>> {
    let affects_action = |m: MountRef<'_>| {
        if m.scope_can_project() || m.is_autofs() {
            return true;
        }
        if m.can_wedge() && !action.mounts.is_empty() {
            let key = RemoteKey::on_mount(m.mount(), Some(m));
            if action.mounts.iter().any(|remote| remote.overlaps(&key)) {
                return true;
            }
        }
        action.local.as_ref().is_some_and(|local| {
            (local.mount.same_mount(m) || local.mount.can_alias(m))
                && direct_conflict(local, m, m.mount(), None, hit)
        })
    };
    let mut checks = Vec::new();
    let mut relevant = HashSet::new();
    // A mount only needs a coverage check if it or a descendant can affect the action.
    for (mount, parent) in table.scope_mounts().rev() {
        let Some(parent) = parent else { continue };
        let affects_action = affects_action(mount);
        if affects_action || relevant.contains(&mount.scope_id()) {
            relevant.insert(parent.scope_id());
            checks.push(Nested { mount, parent, affects_action });
        }
    }
    checks
}

fn direct_conflict(
    action: &Local<'_>,
    job_mount: MountRef<'_>,
    job_path: &Path,
    group: Option<&[&Path]>,
    hit: &impl Fn(&OsStr) -> bool,
) -> bool {
    let (act, act_path) = (action.mount, action.canon.as_path());
    match act.scope_suffix(act_path, job_mount, job_path) {
        Some(branch) => group.is_none_or(|sources| {
            let branch_name = branch.and_then(norm_name);
            sources.iter().any(|s| {
                s.file_name().is_none_or(|leaf| match branch {
                    None => hit(leaf),
                    Some(branch) => leaf == branch || (branch_name.is_some() && norm_name(leaf) == branch_name),
                })
            })
        }),
        None => job_mount.scope_suffix(job_path, act, act_path).flatten().is_some_and(hit),
    }
}

pub(super) fn nested_conflict(
    table: &MountTable,
    job_mount: MountRef<'_>,
    job_path: &Path,
    coverage: Coverage<'_>,
    action_mount: Option<MountRef<'_>>,
    nested: &[Nested<'_>],
) -> bool {
    let incoming = match coverage {
        Coverage::TransferTarget(sources)
            if !crate::backend::fatnames::is_fat_fstype(job_mount.fstype())
                && nested.iter().any(|entry| entry.mount.is_autofs()) =>
        {
            Some(sources)
        }
        _ => None,
    };
    let (mut selected, mut arrivals) = (None, None);
    let mut covered = HashMap::new();
    for &Nested { mount, parent, affects_action } in nested.iter().rev() {
        let touched = if let Some(&touched) = covered.get(&parent.scope_id()) {
            touched
        } else {
            let Some(branch) = attachment_branch(table, (job_mount, job_path), mount, parent, action_mount) else {
                continue;
            };
            if let Some(sources) = coverage.group() {
                let names = selected.get_or_insert_with(|| Selected::new(sources.iter().copied(), job_mount));
                if !names.contains(branch) {
                    continue;
                }
            }
            incoming.is_none_or(|sources| {
                let names = arrivals.get_or_insert_with(|| Selected::new(sources.iter().map(|s| s.as_path()), job_mount));
                names.contains(branch)
            })
        };
        // An idle automount under a transfer destination does not cover unrelated disks.
        if affects_action && (touched || !mount.is_autofs()) {
            return true;
        }
        covered.insert(mount.scope_id(), touched);
    }
    false
}

fn attachment_branch<'a>(
    table: &MountTable,
    (job_mount, job_path): (MountRef<'_>, &Path),
    mount: MountRef<'a>,
    parent: MountRef<'a>,
    action_mount: Option<MountRef<'_>>,
) -> Option<&'a OsStr> {
    if let Ok(suffix) = mount.mount().strip_prefix(job_path) {
        return suffix.iter().next();
    }
    if !parent.can_alias(job_mount) && !parent.same_mount(job_mount) {
        return None;
    }
    // A child visible only inside a narrower bind view is separate from the backing view.
    if !mount.scope_can_project()
        && action_mount.is_some_and(|action| action.same_mount(mount))
        && parent.scope_suffix(parent.mount(), job_mount, job_path).flatten().is_some()
    {
        return None;
    }
    // The attachment belongs to the parent filesystem, before crossing into the child mount.
    let mut tail = parent.scope_tail(mount.mount(), job_mount, job_path)?;
    let branch = tail.next()?;
    if !parent.same_mount(job_mount) {
        let mut mapped = job_path.join(branch);
        mapped.extend(tail);
        if table.scope_enclosing(&mapped).is_some_and(|m| !m.same_mount(job_mount)) {
            return None;
        }
    }
    Some(branch)
}

pub(super) fn remote_path_conflicts(
    table: &MountTable,
    remote: &Remote,
    job: &Local<'_>,
    group: Option<&[&Path]>,
    hit: &impl Fn(&OsStr) -> bool,
) -> bool {
    if group.is_none() && remote.chain.contains(&job.id) {
        return true;
    }
    let mut choices = None;
    std::iter::once(&remote.path).chain(&remote.links).chain(&remote.detours).any(|path| {
        let mut selects = |branch: Option<&OsStr>| group.is_none_or(|sources| {
            let choices = choices.get_or_insert_with(|| Selected::new(sources.iter().copied(), job.mount));
            match branch {
                Some(branch) => choices.contains(branch),
                None => choices.exact.iter().any(|leaf| hit(leaf)),
            }
        });
        let spelled = path.strip_prefix(&job.canon).ok().map(|tail| tail.iter().next());
        if spelled.is_some_and(&mut selects) {
            return true;
        }
        if job.canon.strip_prefix(path).ok().and_then(|tail| tail.iter().next()).is_some_and(hit) {
            return true;
        }
        table.scope_enclosing(path).is_some_and(|mount| {
            (mount.same_mount(job.mount) || mount.can_alias(job.mount))
                && (mount.scope_suffix(path, job.mount, &job.canon).is_some_and(selects)
                    || job.mount.scope_suffix(&job.canon, mount, path).flatten().is_some_and(hit))
        })
    })
}

struct Selected<'a> {
    exact: HashSet<&'a OsStr>,
    folded: Option<HashSet<String>>,
}

impl<'a> Selected<'a> {
    fn new(sources: impl ExactSizeIterator<Item = &'a Path>, mount: MountRef<'_>) -> Self {
        let size = sources.len();
        let mut exact = HashSet::with_capacity(size);
        let mut folded = mount.scope_folds_names().then(|| HashSet::with_capacity(size));
        for leaf in sources.filter_map(Path::file_name) {
            #[cfg(test)]
            super::round2_tests::branch_work();
            exact.insert(leaf);
            if let Some(folded) = &mut folded
                && let Some(name) = norm_name(leaf)
            {
                folded.insert(name);
            }
        }
        Self { exact, folded }
    }

    fn contains(&self, branch: &OsStr) -> bool {
        #[cfg(test)]
        super::round2_tests::branch_work();
        self.exact.contains(branch) || self.folded.as_ref().is_some_and(|choices| {
            norm_name(branch).is_some_and(|name| choices.contains(&name))
        })
    }
}
