// Scope builders for live operations and queued jobs, including Trash roots for replacing ops.
use super::super::super::{jobwork::Work, menu_actions::Selected};
use super::proof::Proof;
use super::walk::{is_local_link, is_remote_or_present, walk_path, Walk};
use crate::backend::{archivework::workhome, iomount::mount_table, mountinfo::MountTable};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) struct LiveScope {
    pub sources: Vec<PathBuf>,
    pub targets: Vec<PathBuf>,
    // Only the first targets are transfer destinations whose incoming names are known.
    pub(super) transfer_targets: usize,
    pub(super) proof: Proof,
}

impl LiveScope {
    fn new(sources: Vec<PathBuf>, targets: Vec<PathBuf>, transfer_targets: usize) -> Self {
        Self { sources, targets, transfer_targets, proof: Proof::default() }
    }

    // Every folder the operation goes through on its way to an item.
    pub(super) fn folders(&self) -> HashSet<PathBuf> {
        let parents: HashSet<&Path> = self.sources.iter().filter_map(|source| source.parent()).collect();
        parents.into_iter().map(Path::to_path_buf).chain(self.targets.iter().cloned()).collect()
    }

    fn proving(self) -> Self {
        let folders = self.folders();
        self.proof.start(move |_| folders);
        self
    }
}

pub(crate) fn trash_scope(sources: &[PathBuf]) -> Option<LiveScope> {
    let table = mount_table().ok()?;
    let home = crate::backend::hometrash::home_trash_root()?;
    let roots = crate::backend::topdirtrash::roots();
    Some(trash_scope_in(sources, home, roots, &table).proving())
}

pub(super) fn trash_scope_in(
    sources: &[PathBuf],
    home: PathBuf,
    roots: Vec<PathBuf>,
    table: &MountTable,
) -> LiveScope {
    let (mut srcs, mut tgts) = (sources.to_vec(), Vec::new());
    push_trash_roots(sources, home, roots, table, &mut srcs, &mut tgts);
    LiveScope::new(srcs, tgts, 0)
}

pub(crate) fn transfer_scope(sources: Vec<PathBuf>, dest: PathBuf, replaces: bool) -> Option<LiveScope> {
    let mut tgts = vec![dest];
    if !replaces {
        return Some(LiveScope::new(sources, tgts, 1).proving());
    }
    let table = mount_table().ok()?;
    let mut srcs = sources;
    add_replace_trash(&mut srcs, &mut tgts, &table)?;
    Some(LiveScope::new(srcs, tgts, 1).proving())
}

pub(crate) fn duplicate_scope(sources: &[PathBuf], path: &str) -> Option<LiveScope> {
    let mut tgts = std::iter::once(flea::bytename::exact(path))
        .chain(sources.iter().cloned())
        .map(|p| p.parent().map(Path::to_path_buf))
        .collect::<Option<Vec<_>>>()?;
    tgts.sort();
    tgts.dedup();
    Some(LiveScope::new(sources.to_vec(), tgts, 0).proving())
}

fn add_replace_trash(
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
    table: &MountTable,
) -> Option<()> {
    let home = crate::backend::hometrash::home_trash_root()?;
    let roots = crate::backend::topdirtrash::roots();
    let mut items = tgts.clone();
    for d in tgts.iter() {
        match walk_path(d, table) {
            Ok(Walk::Local { hops, .. }) | Ok(Walk::Remote { hops, .. }) => {
                for h in hops {
                    if !items.contains(&h) {
                        items.push(h);
                    }
                }
            }
            Err(()) => return None,
        }
    }
    push_trash_roots(&items, home, roots, table, srcs, tgts);
    Some(())
}

fn push_trash_roots(
    items: &[PathBuf],
    home: PathBuf,
    roots: Vec<PathBuf>,
    table: &MountTable,
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
) {
    let mut candidates = Vec::with_capacity(1 + roots.len() + 2);
    candidates.push(home);
    candidates.extend(roots);
    // Trash acts on each link itself, so resolve each parent folder's links once per batch.
    let mut parents: HashMap<&Path, PathBuf> = HashMap::new();
    let mut mounts: Vec<&Path> = items
        .iter()
        .filter_map(|s| {
            let (Some(parent), Some(name)) = (s.parent(), s.file_name()) else {
                return table.enclosing_spelled(s).map(|m| m.mount());
            };
            let base = parents
                .entry(parent)
                .or_insert_with(|| table.resolve_path(parent).into_owned());
            table.enclosing_raw(&base.join(name)).map(|m| m.mount())
        })
        .collect();
    mounts.sort_unstable();
    mounts.dedup();
    let own = format!(".Trash-{}", crate::backend::manifestdir::current_uid());
    for mount in mounts {
        candidates.push(mount.join(".Trash"));
        candidates.push(mount.join(&own));
    }
    candidates.sort();
    candidates.dedup();
    // Runs on the loop, so a Trash root on or behind a remote or autofs mount is never lstat'd.
    for d in candidates {
        if is_remote_or_present(&d, table) {
            tgts.push(d);
        } else {
            srcs.push(d);
        }
    }
}

// A command opens a selected link's target, so every hop is a source and a folder or server at the end is a target.
fn add_link_targets(
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
    table: &MountTable,
) -> Option<()> {
    let mut bases: HashMap<&Path, PathBuf> = HashMap::new();
    let mut found = Vec::new();
    for item in srcs.iter() {
        let (parent, name) = (item.parent()?, item.file_name()?);
        let base = bases
            .entry(parent)
            .or_insert_with(|| table.resolve_path(parent).into_owned());
        if !is_local_link(&base.join(name), table).ok()? {
            continue;
        }
        let (hops, on_server) = match walk_path(item, table).ok()? {
            Walk::Local { hops, .. } => (hops, false),
            Walk::Remote { hops, .. } => (hops, true),
        };
        tgts.extend(hops.last().filter(|end| on_server || end.is_dir()).cloned());
        found.extend(hops);
    }
    srcs.extend(found);
    Some(())
}

pub(super) fn work_roots(
    work: &Work,
    table: &MountTable,
    work_dir: &workhome::WorkSlot,
) -> Option<LiveScope> {
    let mut s = Vec::new();
    let mut add = |p: &[String], sel: Option<&[Selected]>| {
        s.extend(
            p.iter()
                .filter(|x| !x.is_empty())
                .map(flea::bytename::exact),
        );
        s.extend(sel.into_iter().flatten().map(|i| i.path.clone()));
    };
    let mut transfer_targets = 0;
    let t = match work {
        Work::Transfer {
            paths,
            dest,
            selection,
            destination,
            policy,
            ..
        } => {
            add(paths, selection.as_deref());
            let mut v = vec![dest.clone()];
            if let Some(h) = destination {
                v.push(h.path.clone());
            }
            transfer_targets = v.len();
            if policy.can_replace() {
                add_replace_trash(&mut s, &mut v, table)?;
            }
            v
        }
        Work::Archive {
            compressing,
            paths,
            archive,
            dest,
            selection,
            ..
        } => {
            add(paths, selection.as_deref());
            if !compressing {
                s.push(archive.clone());
                match walk_path(archive, table) {
                    Ok(Walk::Local { hops, .. }) | Ok(Walk::Remote { hops, .. }) => {
                        for h in hops {
                            if !s.contains(&h) {
                                s.push(h);
                            }
                        }
                    }
                    Err(()) => return None,
                }
            }
            let mut v = vec![dest.parent()?.to_path_buf()];
            if let Some(dir) = workhome::read_slot(work_dir) {
                v.push(dir);
            }
            v
        }
        Work::Send {
            paths, selection, ..
        } => {
            add(paths, selection.as_deref());
            vec![]
        }
        Work::Rclone(r) => {
            add(&r.paths, r.selection.as_deref());
            vec![]
        }
        Work::Action {
            paths, selection, ..
        } => {
            add(paths, selection.as_deref());
            if s.is_empty() {
                return None;
            }
            // An action runs in each item's folder, so every selected folder is a target dir.
            let mut parents: Vec<&Path> = s
                .iter()
                .map(|p| p.parent())
                .collect::<Option<_>>()?;
            parents.sort_unstable();
            parents.dedup();
            let mut v = parents.into_iter().map(Path::to_path_buf).collect();
            add_link_targets(&mut s, &mut v, table)?;
            v
        }
    };
    Some(LiveScope::new(s, t, transfer_targets))
}
