// What a write does in one folder: the items it takes whole, the names it makes there, and the job folders it would meet.
use super::mounts::{self, Coverage, Nested};
use super::walk::{look, lstat_id, norm_name, resolve_dir, FileId, Local, Place, Remote, RemoteKey};
use super::LiveScope;
use crate::backend::mountinfo::{MountRef, MountTable};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Want<'a> {
    pub(super) parent: Option<&'a Path>,
    // Moved, removed or changed as a whole.
    pub(super) items: Vec<&'a OsStr>,
    // Made under exactly these names.
    pub(super) names: Vec<&'a OsStr>,
    // Made under a name that starts like this, already folded; an empty one stands for any name.
    pub(super) starts: Vec<String>,
}

#[derive(Default)]
pub(super) struct Act<'a> {
    pub(super) local: Option<Local<'a>>,
    pub(super) remote: Option<Remote>,
    // The items that are links, spelled where each one sits.
    pub(super) links: Vec<PathBuf>,
    // What each item was here, by its name; None where nothing had it.
    pub(super) items: Vec<(OsString, Option<FileId>)>,
    // The items that are mount points of a server, by name, and where each one was found.
    pub(super) roots: Vec<(OsString, PathBuf)>,
    // Every item and name in a folder on a server, all on that folder's own mount.
    pub(super) leaves: Vec<PathBuf>,
    pub(super) mounts: Vec<RemoteKey>,
    ids: HashSet<FileId>,
    names: HashSet<String>,
    starts: Vec<String>,
    nested: Vec<Nested<'a>>,
}

impl<'a> Act<'a> {
    pub(super) fn resolve(want: Want<'_>, table: &'a MountTable) -> Result<Self, ()> {
        let mut act = Act { starts: want.starts, ..Default::default() };
        let items = want.items.into_iter().map(|name| (true, name));
        let named = items.chain(want.names.into_iter().map(|name| (false, name)));
        let local = match resolve_dir(want.parent.ok_or(())?, table)? {
            Place::Remote(remote) => {
                // The worker follows no link to a server, so such a path is refused before any job is compared.
                if !remote.trail.is_empty() {
                    return Err(());
                }
                let mount = table.scope_enclosing(&remote.path).ok_or(())?;
                for (_, name) in named {
                    let candidate = remote.path.join(name);
                    if table.scope_enclosing(&candidate).is_none_or(|m| !m.same_mount(mount)) {
                        return Err(());
                    }
                    act.names.insert(norm_name(name).ok_or(())?);
                    act.leaves.push(candidate);
                }
                act.mounts.push(remote.key.clone());
                act.remote = Some(remote);
                return Ok(act);
            }
            Place::Local(local) => local,
        };
        for (is_item, name) in named {
            let cand = local.canon.join(name);
            act.names.insert(norm_name(name).ok_or(())?);
            if table.is_autofs(&cand) {
                return Err(());
            }
            if is_item && table.is_remote_raw(&cand) {
                act.mounts.push(RemoteKey::of(&cand, table));
                act.roots.push((name.to_os_string(), cand));
                continue;
            }
            if table.is_remote_raw(&cand)
                || table.enclosing_raw(&cand).is_none_or(|m| m.stops_link_walk() || !m.scope_has_coordinates() || m.scope_at_root(&cand))
            {
                return Err(());
            }
            let found = look(&cand, true)?;
            if is_item {
                act.items.push((name.to_os_string(), found.as_ref().map(|meta| (meta.dev(), meta.ino()))));
            }
            if let Some(meta) = found {
                act.ids.insert((meta.dev(), meta.ino()));
                if is_item && meta.is_symlink() {
                    act.links.push(cand);
                }
            }
        }
        // Every job below a folder used as a whole goes through it.
        if act.starts.iter().any(String::is_empty) {
            act.ids.insert(local.id);
        }
        act.local = Some(local);
        Ok(act)
    }

    // Anything on one server, wherever it lies there.
    pub(super) fn server(key: RemoteKey) -> Self {
        Self { mounts: vec![key], ..Default::default() }
    }

    // A folder used as a whole, under names nobody knows yet.
    pub(super) fn folder(folder: &Path, table: &'a MountTable) -> Result<Self, ()> {
        Self::resolve(Want { parent: Some(folder), starts: vec![String::new()], ..Default::default() }, table)
    }

    // Finds the mounts this action could meet a job through, once for every job.
    pub(super) fn ready(mut self, table: &'a MountTable) -> Self {
        self.nested = mounts::nested_mounts(table, &self, &|name| self.hits(name));
        self
    }

    // The local mount an action writes through, including a bind beneath a remote mount.
    pub(super) fn local_view<'t>(&'t self, table: &'t MountTable) -> Option<(MountRef<'t>, &'t Path)> {
        if let Some(local) = &self.local {
            return Some((local.mount, local.canon.as_path()));
        }
        let path = self.remote.as_ref()?.path.as_path();
        table.scope_enclosing(path).filter(|m| !m.can_wedge()).map(|m| (m, path))
    }

    fn hits(&self, name: &OsStr) -> bool {
        #[cfg(test)]
        super::round5_tests::leaf_check();
        norm_name(name).is_none_or(|name| {
            self.names.contains(&name) || self.starts.iter().any(|start| name.starts_with(start.as_str()))
        })
    }

    // Whether a path lies in or below something this action names in its folder.
    pub(super) fn carries(&self, path: &Path) -> bool {
        let dir = self.local.as_ref().map(|local| &local.canon).or(self.remote.as_ref().map(|remote| &remote.path));
        let below = dir.and_then(|dir| path.strip_prefix(dir).ok());
        below.and_then(|tail| tail.iter().next()).is_some_and(|name| self.hits(name))
    }

    pub(super) fn meets(&self, table: &MountTable, dir: &Path, place: &Place<'_>, coverage: Coverage<'_>, scope: &LiveScope) -> bool {
        let job = match place {
            Place::Local(job) => job,
            Place::Remote(remote) => return self.meets_remote(table, dir, remote, coverage, scope),
        };
        let Local { id: jp_id, canon: jp_canon, chain: jp_chain, .. } = job;
        if self.mounts.iter().any(|m| m.opaque) {
            return true;
        }
        let hit = |l: &OsStr| self.hits(l);
        if mounts::conflicts(table, self, job, coverage, &hit, &self.nested) {
            return true;
        }
        let group = coverage.group();
        let Some(action) = &self.local else {
            return self.remote.as_ref().is_some_and(|remote| {
                mounts::remote_path_conflicts(table, remote, job, group, &hit)
            });
        };
        let Local { id: sd_id, canon: sd_canon, chain: sd_chain, .. } = action;
        if jp_chain.iter().any(|id| self.ids.contains(id)) {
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
            table.is_autofs(&item)
                || (!table.is_remote_raw(&item)
                    && lstat_id(&item, true)
                        .map_or(true, |o| o.is_some_and(|id| sd_chain.contains(&id))))
        })
    }

    fn meets_remote(&self, table: &MountTable, dir: &Path, job: &Remote, coverage: Coverage<'_>, scope: &LiveScope) -> bool {
        job.key.opaque
            || job.chain.iter().any(|id| self.ids.contains(id))
            || self.mounts.iter().any(|m| m.opaque || m.overlaps(&job.key))
            || self.carries(&job.key.mount)
            || table.scope_enclosing(&job.path).is_none_or(|mount| {
                // The walk stopped at a remote boundary, so a local view or an unproven path behind it may lead anywhere.
                !mount.can_wedge() || !scope.stays_at(dir, &job.path, mount, coverage) || mounts::nested_conflict(
                    table, mount, &job.path, coverage,
                    self.local.as_ref().map(|local| local.mount), &self.nested,
                )
            })
    }
}
