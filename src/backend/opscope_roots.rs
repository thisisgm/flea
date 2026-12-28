// Scope builders for live operations and queued jobs, including Trash roots for replacing ops.
use super::super::super::{jobwork::Work, menu_actions::Selected};
use super::mounts::Coverage;
use super::proof::Proof;
use super::walk::{is_link, is_remote_or_present, walk_path, Walk};
use crate::backend::{archivework::workhome, iomount::mount_table, mountinfo::{MountRef, MountTable}};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) struct LiveScope {
    pub sources: Vec<PathBuf>,
    pub targets: Vec<PathBuf>,
    // Only the first targets are transfer destinations whose incoming names are known.
    pub(super) transfer_targets: usize,
    // The archive stage and the Trash roots of a mount: the operation makes or opens these itself and follows no link there.
    pub(super) owned: Vec<PathBuf>,
    // An action's items on a server: any of them could be a link to a local folder, until the worker has read it.
    pub(super) unread: Vec<PathBuf>,
    pub(super) proof: Proof,
}

impl LiveScope {
    fn new(sources: Vec<PathBuf>, targets: Vec<PathBuf>, transfer_targets: usize) -> Self {
        Self { sources, targets, transfer_targets, owned: Vec::new(), unread: Vec::new(), proof: Proof::default() }
    }

    fn owning(self, owned: Vec<PathBuf>) -> Self {
        Self { owned, ..self }
    }

    fn proved(self, proof: Proof) -> Self {
        Self { proof, ..self }
    }

    // Whether dir can only lead to path on its server for as long as the operation runs.
    pub(super) fn stays_at(&self, dir: &Path, path: &Path, mount: MountRef<'_>, coverage: Coverage<'_>) -> bool {
        // The same folder as a source or a destination is opened by name like any other.
        let own = matches!(coverage, Coverage::Tree) && self.owned.iter().any(|own| own == dir);
        let around = || dir.parent().zip(path.parent()).is_some_and(|(dir, path)| self.proof.holds(dir, path, mount));
        (own && around()) || self.proof.holds(dir, path, mount)
    }
}

pub(crate) fn trash_scope(sources: &[PathBuf]) -> Option<LiveScope> {
    let table = mount_table().ok()?;
    let home = crate::backend::hometrash::home_trash_root()?;
    let roots = crate::backend::topdirtrash::roots();
    Some(trash_scope_in(sources, home, roots, &table).proved(Proof::over(&[], sources)))
}

pub(super) fn trash_scope_in(
    sources: &[PathBuf],
    home: PathBuf,
    roots: Vec<PathBuf>,
    table: &MountTable,
) -> LiveScope {
    let (mut srcs, mut tgts) = (sources.to_vec(), Vec::new());
    let owned = push_trash_roots(sources, home, roots, table, &mut srcs, &mut tgts);
    LiveScope::new(srcs, tgts, 0).owning(owned)
}

pub(crate) fn transfer_scope(sources: Vec<PathBuf>, dest: PathBuf, replaces: bool) -> Option<LiveScope> {
    let mut tgts = vec![dest];
    let proof = Proof::over(&tgts, &sources);
    if !replaces {
        return Some(LiveScope::new(sources, tgts, 1).proved(proof));
    }
    let table = mount_table().ok()?;
    let mut srcs = sources;
    let owned = add_replace_trash(&mut srcs, &mut tgts, &table)?;
    Some(LiveScope::new(srcs, tgts, 1).owning(owned).proved(proof))
}

pub(crate) fn duplicate_scope(sources: &[PathBuf], path: &str) -> Option<LiveScope> {
    let mut tgts = std::iter::once(flea::bytename::exact(path))
        .chain(sources.iter().cloned())
        .map(|p| p.parent().map(Path::to_path_buf))
        .collect::<Option<Vec<_>>>()?;
    tgts.sort();
    tgts.dedup();
    let proof = Proof::over(&tgts, sources);
    Some(LiveScope::new(sources.to_vec(), tgts, 0).proved(proof))
}

fn add_replace_trash(
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
    table: &MountTable,
) -> Option<Vec<PathBuf>> {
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
    Some(push_trash_roots(&items, home, roots, table, srcs, tgts))
}

// Answers the roots at the top of a mount, which Trash opens one name at a time and never through a link.
fn push_trash_roots(
    items: &[PathBuf],
    home: PathBuf,
    roots: Vec<PathBuf>,
    table: &MountTable,
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
) -> Vec<PathBuf> {
    let mut candidates = roots;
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
    let owned = candidates.clone();
    if let Err(at) = candidates.binary_search(&home) {
        candidates.insert(at, home);
    }
    // Runs on the loop, so a Trash root on or behind a remote or autofs mount is never lstat'd.
    for d in candidates {
        if is_remote_or_present(&d, table) {
            tgts.push(d);
        } else {
            srcs.push(d);
        }
    }
    owned
}

// A command opens a selected link's target, so every hop is a source and a folder or server at the end is a target.
// Answers the items on a server, whose links only the worker may read.
fn add_link_targets(
    srcs: &mut Vec<PathBuf>,
    tgts: &mut Vec<PathBuf>,
    table: &MountTable,
) -> Option<Vec<PathBuf>> {
    let mut bases: HashMap<&Path, PathBuf> = HashMap::new();
    let (mut found, mut unread) = (Vec::new(), Vec::new());
    for item in srcs.iter() {
        let (parent, name) = (item.parent()?, item.file_name()?);
        let base = bases
            .entry(parent)
            .or_insert_with(|| table.resolve_path(parent).into_owned());
        match is_link(&base.join(name), table).ok()? {
            Some(true) => {}
            Some(false) => continue,
            None => {
                unread.push(item.clone());
                continue;
            }
        }
        let (hops, on_server) = match walk_path(item, table).ok()? {
            Walk::Local { hops, .. } => (hops, false),
            Walk::Remote { hops, .. } => (hops, true),
        };
        tgts.extend(hops.last().filter(|end| on_server || end.is_dir()).cloned());
        found.extend(hops);
    }
    srcs.extend(found);
    Some(unread)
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
    let (mut transfer_targets, mut owned, mut unread) = (0, Vec::new(), Vec::new());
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
                owned = add_replace_trash(&mut s, &mut v, table)?;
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
            owned.extend(workhome::read_slot(work_dir));
            v.extend(owned.iter().cloned());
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
            unread = add_link_targets(&mut s, &mut v, table)?;
            v
        }
    };
    Some(LiveScope { unread, ..LiveScope::new(s, t, transfer_targets).owning(owned) })
}
