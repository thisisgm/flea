use super::walk::{norm_name, Local, Remote, RemoteKey};
use super::Act;
use crate::backend::mountinfo::{MountRef, MountTable};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::Path;

pub(super) fn conflicts(
    table: &MountTable,
    action: &Act<'_>,
    job: &Local<'_>,
    group: Option<&[&Path]>,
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
            && direct_conflict(local, job.mount, &job.canon, group, hit)
        {
            return true;
        }
    } else if job.mount.scope_can_project() {
        return true;
    }

    nested_conflict(
        table, job.mount, &job.canon, group, action.local.as_ref().map(|local| local.mount), nested,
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
    group: Option<&[&Path]>,
    action_mount: Option<MountRef<'_>>,
    nested: &[Nested<'_>],
) -> bool {
    let mut selected = None;
    let mut covered = HashSet::new();
    for &Nested { mount, parent, affects_action } in nested.iter().rev() {
        let reachable = covered.contains(&parent.scope_id())
            || attachment_branch(table, (job_mount, job_path), mount, parent, action_mount).is_some_and(|branch| {
                group.is_none_or(|sources| {
                    let choices = selected.get_or_insert_with(|| Selected::new(sources, job_mount));
                    choices.contains(branch)
                })
            });
        if reachable {
            if affects_action {
                return true;
            }
            covered.insert(mount.scope_id());
        }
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
) -> bool {
    if group.is_none() && remote.chain.contains(&job.id) {
        return true;
    }
    let mut choices = None;
    std::iter::once(&remote.path).chain(&remote.links).chain(&remote.detours).any(|path| {
        let branch = match path.strip_prefix(&job.canon) {
            Ok(tail) => Some(tail.iter().next()),
            Err(_) => table.scope_enclosing(path).and_then(|mount| {
                (mount.same_mount(job.mount) || mount.can_alias(job.mount))
                    .then(|| mount.scope_suffix(path, job.mount, &job.canon)).flatten()
            }),
        };
        branch.is_some_and(|branch| group.is_none_or(|sources| {
            branch.is_some_and(|branch| {
                choices.get_or_insert_with(|| Selected::new(sources, job.mount)).contains(branch)
            })
        }))
    })
}

struct Selected<'a> {
    exact: HashSet<&'a OsStr>,
    folded: Option<HashSet<String>>,
}

impl<'a> Selected<'a> {
    fn new(sources: &[&'a Path], mount: MountRef<'_>) -> Self {
        let mut exact = HashSet::with_capacity(sources.len());
        let mut folded = mount.scope_folds_names().then(|| HashSet::with_capacity(sources.len()));
        for leaf in sources.iter().filter_map(|s| s.file_name()) {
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
