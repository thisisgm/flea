// Conservative path-conflict gate for mkdir, newfile, and single-item rename while jobs run.
use super::super::jobs::State;
use super::Ops;
use crate::backend::{iomount::mount_table, mountinfo::{has_trailing_follow, MountRef, MountTable}};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[path = "opscope_roots.rs"]
mod roots;
#[path = "opscope_mounts.rs"]
mod mounts;
#[path = "opscope_parent.rs"]
mod parent;
#[path = "opscope_proof.rs"]
mod proof;
pub(crate) use proof::{Proof, View, MOVED};
pub(crate) use parent::CHANGED as PARENT_CHANGED;
use mounts::Coverage;
use parent::{Admission, Parent, RemoteParent};
#[path = "opscope_walk.rs"]
mod walk;

#[cfg(test)]
use roots::trash_scope_in;
use roots::work_roots;
pub(crate) use roots::{duplicate_scope, transfer_scope, trash_scope, LiveScope};

use walk::{lstat_id, norm_name, normal_leaf, resolve_dir, FileId, Local, Place, Remote, RemoteKey};

type Req<'a> = (&'a Path, Option<&'a Path>, Option<&'a str>, Option<&'a str>);

#[derive(Default)]
struct Act<'a> {
    local: Option<Local<'a>>,
    remote: Option<Remote>,
    ids: Vec<FileId>,
    names: Vec<String>,
    auto: Option<String>,
    old_canon: Option<PathBuf>,
    mounts: Vec<RemoteKey>,
}

struct Gate<'a> {
    table: &'a MountTable,
    cache: HashMap<PathBuf, Result<Place<'a>, ()>>,
    act: Act<'a>,
    nested: Vec<mounts::Nested<'a>>,
}

pub(crate) fn admit_mkdir(ops: &Ops, parent: &str, name: &str, base: Option<&str>) -> Result<Option<Admission>, ()> {
    let d = flea::bytename::exact(parent);
    if name.is_empty() {
        admit(ops, (&d, None, None, Some(base.unwrap_or("New Folder"))))
    } else {
        admit(ops, (&d, None, Some(name), None))
    }
}

pub(crate) fn admit_newfile(ops: &Ops, parent: &str, name: &str) -> Result<Option<Admission>, ()> {
    let d = flea::bytename::exact(parent);
    admit(ops, (&d, None, Some(name), None))
}

pub(crate) fn admit_rename(ops: &Ops, path: &str, to: &str) -> Result<Option<Admission>, ()> {
    let old = flea::bytename::exact(path);
    match old.parent() {
        Some(p) => admit(ops, (p, Some(&old), Some(to), None)),
        None if active(ops) => Err(()),
        None => Ok(None),
    }
}

// The folders the live operation's scope is proven on, which its worker takes.
pub(crate) fn live_proof(ops: &Ops) -> Proof {
    ops.live_scope.as_ref().map(|(_, scope)| scope.proof.clone()).unwrap_or_default()
}

fn active(ops: &Ops) -> bool {
    ops.live.running().is_some() || ops.jobs.unfinished() > 0
}

fn admit(ops: &Ops, req: Req<'_>) -> Result<Option<Admission>, ()> {
    if !active(ops) {
        return Ok(None);
    }
    let table = mount_table().map_err(|_| ())?;
    let act = checked_action(ops, req, &table)?;
    if let Some(local) = &act.local {
        return Parent::hold(local).map(|parent| Some(Admission::Local(parent)));
    }
    let remote = act.remote.ok_or(())?;
    RemoteParent::checked(&remote.path, &table).map(|parent| Some(Admission::Remote(parent)))
}

#[cfg(test)]
fn blocks_mkdir(ops: &Ops, parent: &str, name: &str, base: Option<&str>) -> bool {
    admit_mkdir(ops, parent, name, base).is_err()
}

#[cfg(test)]
fn blocks_newfile(ops: &Ops, parent: &str, name: &str) -> bool {
    admit_newfile(ops, parent, name).is_err()
}

#[cfg(test)]
fn blocks_rename(ops: &Ops, path: &str, to: &str) -> bool {
    admit_rename(ops, path, to).is_err()
}

#[cfg(test)]
fn blocks_in(ops: &Ops, req: Req<'_>, table: &MountTable) -> bool {
    checked_action(ops, req, table).is_err()
}

fn checked_action<'a>(ops: &Ops, req: Req<'_>, table: &'a MountTable) -> Result<Act<'a>, ()> {
    if !table.scope_ready() {
        return Err(());
    }
    let act = resolve_action(req, table)?;
    let nested = mounts::nested_mounts(table, &act, &|name| act.hits(name));
    let mut gate = Gate {
        table,
        cache: HashMap::new(),
        act,
        nested,
    };
    if let Some(lid) = ops.live.running() {
        let ok = ops
            .live_scope
            .as_ref()
            .is_some_and(|(id, sc)| *id == lid && !gate.conflicts(sc));
        if !ok {
            return Err(());
        }
    }
    let conflict = ops.jobs
        .rows
        .iter()
        .filter(|j| matches!(j.state, State::Waiting | State::Running))
        .any(|j| {
            j.work
                .as_ref()
                .and_then(|w| work_roots(w, table, &j.work_dir))
                .is_none_or(|scope| gate.conflicts(&LiveScope { proof: j.proof.clone(), ..scope }))
        });
    if conflict { Err(()) } else { Ok(gate.act) }
}

fn resolve_action<'a>((parent, old, leaf, auto): Req<'_>, table: &'a MountTable) -> Result<Act<'a>, ()> {
    let leaf = leaf.map(|n| normal_leaf(n).ok_or(())).transpose()?;
    let auto = auto
        .map(|b| normal_leaf(b).and_then(norm_name).ok_or(()))
        .transpose()?;
    let mut act = Act {
        auto,
        ..Default::default()
    };
    let old_leaf = old.map(|p| p.file_name().ok_or(())).transpose()?;
    let local = match resolve_dir(parent, table)? {
        Place::Remote(remote) => {
            // The worker follows no link to a server, so such a path is refused before any job is compared.
            if !remote.trail.is_empty() {
                return Err(());
            }
            let mount = table.scope_enclosing(&remote.path).ok_or(())?;
            for name in old_leaf.into_iter().chain(leaf) {
                let candidate = remote.path.join(name);
                if table.scope_enclosing(&candidate).is_none_or(|m| !m.same_mount(mount)) {
                    return Err(());
                }
                act.names.push(norm_name(name).ok_or(())?);
            }
            act.mounts.push(remote.key.clone());
            act.remote = Some(remote);
            return Ok(act);
        }
        Place::Local(local) => local,
    };
    for (is_old, name) in old_leaf
        .map(|n| (true, n))
        .into_iter()
        .chain(leaf.map(|n| (false, n)))
    {
        let cand = local.canon.join(name);
        act.names.push(norm_name(name).ok_or(())?);
        if table.is_autofs(&cand) {
            return Err(());
        }
        if is_old && table.is_remote_raw(&cand) {
            act.mounts.push(RemoteKey::of(&cand, table));
            continue;
        }
        if table.is_remote_raw(&cand)
            || table.enclosing_raw(&cand).is_none_or(|m| m.stops_link_walk() || !m.scope_has_coordinates() || m.scope_at_root(&cand))
        {
            return Err(());
        }
        if let Some(fid) = lstat_id(&cand, true)? {
            act.ids.push(fid);
        }
        if is_old {
            act.old_canon = Some(cand);
        }
    }
    act.local = Some(local);
    Ok(act)
}

impl Act<'_> {
    // The local mount an action writes through, including a bind beneath a remote mount.
    fn local_view<'t>(&'t self, table: &'t MountTable) -> Option<(MountRef<'t>, &'t Path)> {
        if let Some(local) = &self.local {
            return Some((local.mount, local.canon.as_path()));
        }
        let path = self.remote.as_ref()?.path.as_path();
        table.scope_enclosing(path).filter(|m| !m.can_wedge()).map(|m| (m, path))
    }

    fn hits(&self, name: &OsStr) -> bool {
        #[cfg(test)]
        round5_tests::leaf_check();
        norm_name(name).is_none_or(|name| {
            self.names.contains(&name)
                || self.auto.as_deref().is_some_and(|base| name.starts_with(base))
        })
    }
}

impl Gate<'_> {
    fn conflicts(&mut self, scope: &LiveScope) -> bool {
        if scope.unread.iter().any(|item| !scope.proof.is_plain(item)) {
            return true;
        }
        if scope.targets.iter().enumerate().any(|(index, target)| {
            let coverage = if index < scope.transfer_targets {
                Coverage::TransferTarget(&scope.sources)
            } else {
                Coverage::Tree
            };
            self.dir_conflicts(target, coverage, scope)
        }) {
            return true;
        }
        let mut by_parent: HashMap<&Path, Vec<&Path>> = HashMap::new();
        for s in &scope.sources {
            if !s.is_absolute() {
                return true;
            }
            // A closing "/" or "/." opens the source as a folder, through a link if it is one now.
            if has_trailing_follow(s) && self.dir_conflicts(s, Coverage::Tree, scope) {
                return true;
            }
            match (s.parent(), s.file_name()) {
                (Some(p), Some(_)) => by_parent.entry(p).or_default().push(s.as_path()),
                _ => {
                    if self.dir_conflicts(s, Coverage::Tree, scope) {
                        return true;
                    }
                }
            }
        }
        by_parent
            .into_iter()
            .any(|(p, g)| self.dir_conflicts(p, Coverage::Selected(&g), scope))
    }

    fn dir_conflicts(&mut self, dir: &Path, coverage: Coverage<'_>, scope: &LiveScope) -> bool {
        if !self.cache.contains_key(dir) {
            self.cache
                .insert(dir.to_path_buf(), resolve_dir(dir, self.table));
        }
        let Ok(place) = &self.cache[dir] else {
            return true;
        };
        let job = match place {
            // The transfer holds the server folder this name led to, not the one it leads to now.
            Place::Local(_) if scope.proof.has_pin(dir) => return true,
            Place::Local(job) => job,
            Place::Remote(remote) => return self.remote_job_conflicts(dir, remote, coverage, scope),
        };
        let Local { id: jp_id, canon: jp_canon, chain: jp_chain, .. } = job;
        if self.act.mounts.iter().any(|m| m.opaque) {
            return true;
        }
        let hit = |l: &OsStr| self.act.hits(l);
        if mounts::conflicts(self.table, &self.act, job, coverage, &hit, &self.nested) {
            return true;
        }
        let group = coverage.group();
        let Some(action) = &self.act.local else {
            return self.act.remote.as_ref().is_some_and(|remote| {
                mounts::remote_path_conflicts(self.table, remote, job, group, &hit)
            });
        };
        let Local { id: sd_id, canon: sd_canon, chain: sd_chain, .. } = action;
        if self.act.ids.iter().any(|id| jp_chain.contains(id)) {
            return true;
        }
        let Some(group) = group else {
            return sd_chain.contains(jp_id)
                || (jp_canon.parent() == Some(sd_canon.as_path())
                    && jp_canon.file_name().is_none_or(hit));
        };
        if sd_id == jp_id {
            return group.iter().any(|s| s.file_name().is_none_or(hit));
        }
        if !sd_chain.contains(jp_id) {
            return false;
        }
        let branch = sd_canon
            .strip_prefix(jp_canon)
            .ok()
            .and_then(|r| r.components().next())
            .and_then(|c| norm_name(c.as_os_str()));
        group.iter().any(|s| {
            let (Some(leaf), Some(norm)) = (s.file_name(), s.file_name().and_then(norm_name))
            else {
                return true;
            };
            if !branch.as_deref().is_none_or(|b| b == norm) {
                return false;
            }
            let item = jp_canon.join(leaf);
            self.table.is_autofs(&item)
                || (!self.table.is_remote_raw(&item)
                    && lstat_id(&item, true)
                        .map_or(true, |o| o.is_some_and(|id| sd_chain.contains(&id))))
        })
    }

    fn remote_job_conflicts(&self, dir: &Path, job: &Remote, coverage: Coverage<'_>, scope: &LiveScope) -> bool {
        job.key.opaque
            || self.act.ids.iter().any(|id| job.chain.contains(id))
            || self.act.mounts.iter().any(|m| m.opaque || m.overlaps(&job.key))
            || self.act.old_canon.as_deref().is_some_and(|o| job.key.mount.starts_with(o))
            || self.table.scope_enclosing(&job.path).is_none_or(|mount| {
                // The walk stopped at a remote boundary, so a local view or an unproven path behind it may lead anywhere.
                !mount.can_wedge() || !scope.stays_at(dir, &job.path, mount, coverage) || mounts::nested_conflict(
                    self.table, mount, &job.path, coverage,
                    self.act.local.as_ref().map(|local| local.mount), &self.nested,
                )
            })
    }
}

#[cfg(test)]
#[path = "opscope_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "opscope_links_tests.rs"]
mod links_tests;

#[cfg(test)]
#[path = "opscope_guard_tests.rs"]
mod guard_tests;

#[cfg(test)]
#[path = "opscope_action_tests.rs"]
mod action_tests;

#[cfg(test)]
#[path = "opscope_mount_tests.rs"]
mod mount_tests;

#[cfg(test)]
#[path = "opscope_round2_tests.rs"]
pub(super) mod round2_tests;

#[cfg(test)]
#[path = "opscope_round3_tests.rs"]
mod round3_tests;

#[cfg(test)]
#[path = "opscope_round4_tests.rs"]
mod round4_tests;

#[cfg(test)]
#[path = "opscope_round5_tests.rs"]
mod round5_tests;

#[cfg(test)]
#[path = "opscope_round6_tests.rs"]
mod round6_tests;

#[cfg(test)]
#[path = "opscope_round7_tests.rs"]
mod round7_tests;

#[cfg(test)]
#[path = "opscope_round7_run_tests.rs"]
mod round7_run_tests;

#[cfg(test)]
#[path = "opscope_round8_tests.rs"]
mod round8_tests;
