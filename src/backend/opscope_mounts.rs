use super::walk::{norm_name, Local};
use crate::backend::mountinfo::MountTable;
use std::ffi::OsStr;
use std::path::Path;

pub(super) fn conflicts(
    table: &MountTable,
    action: &Local<'_>,
    job: &Local<'_>,
    group: Option<&[&Path]>,
    hit: impl Fn(&OsStr) -> bool,
) -> bool {
    let (act, act_path) = (action.mount, action.canon.as_path());
    let (job_mount, job_path) = (job.mount, job.canon.as_path());
    if act.can_alias(job_mount) {
        match act.scope_suffix(act_path, job_mount, job_path) {
            Some(branch) => {
                if group.is_none_or(|sources| {
                    let branch_name = branch.and_then(norm_name);
                    sources.iter().any(|s| {
                        s.file_name().is_none_or(|leaf| match branch {
                            None => hit(leaf),
                            Some(branch) => {
                                leaf == branch
                                    || (branch_name.is_some() && norm_name(leaf) == branch_name)
                            }
                        })
                    })
                }) {
                    return true;
                }
            }
            None => {
                if job_mount.scope_suffix(job_path, act, act_path).flatten().is_some_and(&hit) {
                    return true;
                }
            }
        }
    }
    // A recursive job can enter a mount below its selected item or destination.
    table.mounts().filter(|&m| act.can_alias(m)).any(|m| {
        let mount = m.mount();
        let Some(branch) = mount.strip_prefix(job_path).ok().and_then(|p| p.iter().next()) else {
            return false;
        };
        group.is_none_or(|sources| sources.iter().any(|s| s.file_name() == Some(branch)))
            && (m.scope_is_opaque()
                || act.scope_suffix(act_path, m, mount).is_some()
                || m.scope_suffix(mount, act, act_path).flatten().is_some_and(&hit))
    })
}
