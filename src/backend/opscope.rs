// Conservative path-conflict gate for the writes that may run beside jobs.
use super::super::jobs::State;
use super::Ops;
use crate::backend::{iomount::mount_table, mountinfo::{has_trailing_follow, MountTable}};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[path = "opscope_act.rs"]
mod act;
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
#[path = "opscope_writes.rs"]
mod writes;

#[cfg(test)]
use roots::trash_scope_in;
use roots::work_roots;
pub(crate) use roots::{duplicate_scope, transfer_scope, trash_scope, LiveScope};

use act::{Act, Want};
use walk::{norm_name, normal_leaf, resolve_dir, Place};
pub(crate) use writes::{admit_duplicate, admit_items, admit_link, admit_trash, Stand};

// One action beside one path of a job is one look.
const MAX_LOOKS: usize = 1_000_000;

type Req<'a> = (&'a Path, Option<&'a Path>, Option<&'a str>, Option<&'a str>);

struct Gate<'a> {
    table: &'a MountTable,
    cache: HashMap<PathBuf, Result<Place<'a>, ()>>,
    acts: Vec<Act<'a>>,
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
    pass(ops, vec![act], table)?.pop().ok_or(())
}

// Answers the actions again once none of them meets the live operation or an unfinished job.
fn pass<'a>(ops: &Ops, acts: Vec<Act<'a>>, table: &'a MountTable) -> Result<Vec<Act<'a>>, ()> {
    let acts = acts.into_iter().map(|act| act.ready(table)).collect();
    let mut gate = Gate { table, cache: HashMap::new(), acts };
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
    if conflict { Err(()) } else { Ok(gate.acts) }
}

fn resolve_action<'a>((parent, old, leaf, auto): Req<'_>, table: &'a MountTable) -> Result<Act<'a>, ()> {
    let leaf = leaf.map(|n| normal_leaf(n).ok_or(())).transpose()?;
    let auto = auto
        .map(|b| normal_leaf(b).and_then(norm_name).ok_or(()))
        .transpose()?;
    let old = old.map(|p| p.file_name().ok_or(())).transpose()?;
    let want = Want {
        parent: Some(parent),
        items: old.into_iter().collect(),
        names: leaf.into_iter().collect(),
        starts: auto.into_iter().collect(),
    };
    Act::resolve(want, table)
}

impl Gate<'_> {
    fn conflicts(&mut self, scope: &LiveScope) -> bool {
        // Runs on the request loop, so many folders beside a job of many paths are refused instead of compared.
        let paths = scope.sources.len() + scope.targets.len();
        if self.acts.len() > 1 && self.acts.len().saturating_mul(paths) > MAX_LOOKS {
            return true;
        }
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
        // The transfer holds the server folder this name led to, not the one it leads to now.
        if matches!(place, Place::Local(_)) && scope.proof.has_pin(dir) {
            return true;
        }
        self.acts.iter().any(|act| act.meets(self.table, dir, place, coverage, scope))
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

#[cfg(test)]
#[path = "opscope_writes_tests.rs"]
mod writes_tests;

#[cfg(test)]
#[path = "opscope_writes_mounts_tests.rs"]
mod writes_mounts_tests;

#[cfg(test)]
#[path = "opscope_writes_review_tests.rs"]
mod writes_review_tests;

#[cfg(test)]
#[path = "opscope_writes_covered_tests.rs"]
mod writes_covered_tests;
