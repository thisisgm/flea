// Conservative path-conflict gate for mkdir, newfile, and single-item rename while jobs run.
use super::super::jobs::State;
use super::Ops;
use crate::backend::{iomount::mount_table, mountinfo::MountTable};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[path = "opscope_roots.rs"]
mod roots;
#[path = "opscope_walk.rs"]
mod walk;

#[cfg(test)]
use roots::trash_scope_in;
use roots::work_roots;
pub(crate) use roots::{duplicate_scope, transfer_scope, trash_scope, LiveScope};

use walk::{is_bind, lstat_id, norm_name, normal_leaf, resolve_dir, FileId, Place, RemoteKey};

type Req<'a> = (&'a Path, Option<&'a Path>, Option<&'a str>, Option<&'a str>);

#[derive(Default)]
struct Act {
    local: Option<(FileId, PathBuf, Vec<FileId>)>,
    remote_chain: Vec<FileId>,
    ids: Vec<FileId>,
    names: Vec<String>,
    auto: Option<String>,
    old_canon: Option<PathBuf>,
    mounts: Vec<RemoteKey>,
}

struct Gate<'a> {
    table: &'a MountTable,
    cache: HashMap<PathBuf, Result<Place, ()>>,
    act: Act,
}

pub(crate) fn blocks_mkdir(ops: &Ops, parent: &str, name: &str, base: Option<&str>) -> bool {
    let d = flea::bytename::exact(parent);
    if name.is_empty() {
        blocks(ops, (&d, None, None, Some(base.unwrap_or("New Folder"))))
    } else {
        blocks(ops, (&d, None, Some(name), None))
    }
}

pub(crate) fn blocks_newfile(ops: &Ops, parent: &str, name: &str) -> bool {
    let d = flea::bytename::exact(parent);
    blocks(ops, (&d, None, Some(name), None))
}

pub(crate) fn blocks_rename(ops: &Ops, path: &str, to: &str) -> bool {
    let old = flea::bytename::exact(path);
    match old.parent() {
        Some(p) => blocks(ops, (p, Some(&old), Some(to), None)),
        None => ops.live.running().is_some() || ops.jobs.unfinished() > 0,
    }
}

fn blocks(ops: &Ops, req: Req<'_>) -> bool {
    let active = ops.live.running().is_some() || ops.jobs.unfinished() > 0;
    active && mount_table().map_or(true, |t| blocks_in(ops, req, &t))
}

fn blocks_in(ops: &Ops, req: Req<'_>, table: &MountTable) -> bool {
    let Ok(act) = resolve_action(req, table) else {
        return true;
    };
    let mut gate = Gate {
        table,
        cache: HashMap::new(),
        act,
    };
    if let Some(lid) = ops.live.running() {
        let ok = ops
            .live_scope
            .as_ref()
            .is_some_and(|(id, sc)| *id == lid && !gate.conflicts(&sc.sources, &sc.targets));
        if !ok {
            return true;
        }
    }
    ops.jobs
        .rows
        .iter()
        .filter(|j| matches!(j.state, State::Waiting | State::Running))
        .any(|j| {
            j.work
                .as_ref()
                .and_then(|w| work_roots(w, table, &j.work_dir))
                .is_none_or(|(s, t)| gate.conflicts(&s, &t))
        })
}

fn resolve_action((parent, old, leaf, auto): Req<'_>, table: &MountTable) -> Result<Act, ()> {
    let leaf = leaf.map(|n| normal_leaf(n).ok_or(())).transpose()?;
    let auto = auto
        .map(|b| normal_leaf(b).and_then(norm_name).ok_or(()))
        .transpose()?;
    let mut act = Act {
        auto,
        ..Default::default()
    };
    let (id, canon, chain) = match resolve_dir(parent, table)? {
        Place::Remote(m, ch) => {
            act.mounts.push(m);
            act.remote_chain = ch;
            return Ok(act);
        }
        Place::Local(id, c, ch) => (id, c, ch),
    };
    let old_leaf = old.map(|p| p.file_name().ok_or(())).transpose()?;
    for (is_old, name) in old_leaf
        .map(|n| (true, n))
        .into_iter()
        .chain(leaf.map(|n| (false, n)))
    {
        let cand = canon.join(name);
        act.names.push(norm_name(name).ok_or(())?);
        if table.is_autofs(&cand) {
            return Err(());
        }
        if is_old && table.is_remote_raw(&cand) {
            act.mounts.push(RemoteKey::of(&cand, table));
            continue;
        }
        (!table.is_remote_raw(&cand) && !is_bind(&cand, table))
            .then_some(())
            .ok_or(())?;
        if let Some(fid) = lstat_id(&cand, true)? {
            act.ids.push(fid);
        }
        if is_old {
            act.old_canon = Some(cand);
        }
    }
    act.local = Some((id, canon, chain));
    Ok(act)
}

impl Gate<'_> {
    fn conflicts(&mut self, sources: &[PathBuf], targets: &[PathBuf]) -> bool {
        if targets.iter().any(|d| self.dir_conflicts(d, None)) {
            return true;
        }
        let mut by_parent: HashMap<&Path, Vec<&Path>> = HashMap::new();
        for s in sources {
            if !s.is_absolute() {
                return true;
            }
            match (s.parent(), s.file_name()) {
                (Some(p), Some(_)) => by_parent.entry(p).or_default().push(s.as_path()),
                _ => {
                    if self.dir_conflicts(s, None) {
                        return true;
                    }
                }
            }
        }
        by_parent
            .into_iter()
            .any(|(p, g)| self.dir_conflicts(p, Some(&g)))
    }

    fn dir_conflicts(&mut self, dir: &Path, group: Option<&[&Path]>) -> bool {
        if !self.cache.contains_key(dir) {
            self.cache
                .insert(dir.to_path_buf(), resolve_dir(dir, self.table));
        }
        let Ok(place) = &self.cache[dir] else {
            return true;
        };
        let Place::Local(jp_id, jp_canon, jp_chain) = place else {
            return matches!(place, Place::Remote(jm, jp_chain) if
                self.act.ids.iter().any(|id| jp_chain.contains(id))
                || self.act.mounts.iter().any(|m| m.overlaps(jm))
                || self.act.old_canon.as_deref().is_some_and(|o| jm.mount.starts_with(o)));
        };
        if let Some(group) = group
            && self.table.has_autofs_child(jp_canon)
            && group.iter().any(|s| {
                s.file_name().is_none_or(|leaf| self.table.is_autofs(&jp_canon.join(leaf)))
            })
        {
            return true;
        }
        let Some((sd_id, sd_canon, sd_chain)) = &self.act.local else {
            if self.act.mounts.iter().any(|sm| sm.mount.starts_with(jp_canon)) {
                return true;
            }
            let Some(group) = group else {
                return self.act.remote_chain.contains(jp_id);
            };
            return self.act.remote_chain.contains(jp_id)
                && group.iter().any(|s| {
                    s.file_name().is_none_or(|leaf| {
                        let item = jp_canon.join(leaf);
                        self.table.is_autofs(&item)
                            || (!self.table.is_remote_raw(&item)
                                && lstat_id(&item, true).map_or(true, |o| {
                                    o.is_some_and(|id| self.act.remote_chain.contains(&id))
                                }))
                    })
                });
        };
        if self.act.ids.iter().any(|id| jp_chain.contains(id)) {
            return true;
        }
        let hit = |l: &OsStr| {
            norm_name(l).is_none_or(|n| {
                self.act.names.iter().any(|a| a == &n)
                    || self.act.auto.as_deref().is_some_and(|b| n.starts_with(b))
            })
        };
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
