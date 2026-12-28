// The five writes that run beside an unrelated job: Trash, a confirmed delete, Duplicate, Paste as links and batch permissions.
use super::act::{Act, Want};
use super::parent::leaf_in;
use super::walk::{look, norm_name, walk_path, FileId, RemoteKey, Walk};
use super::{active, pass, roots, Proof};
use crate::backend::collide::Ask;
use crate::backend::iomount::{mount_body, mount_table};
use crate::backend::mountinfo::{has_trailing_follow, MountTable};
use crate::backend::opsdispatch::Ops;
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::undo::ItemIdentity;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// Each folder is resolved on the request loop, and each link followed there.
const MAX_FOLDERS: usize = 1_000;
const MAX_LINKED: usize = 1_000;
// Every length a copy's number can have, up to the last number tried.
const COPY_NUMBERS: [usize; 4] = [1, 2, 10, 100];

// The folders and local items an admitted write was compared with, which its worker checks again before it uses their names.
#[derive(Default)]
pub(crate) struct Stand {
    pub(super) folders: Vec<(PathBuf, FileId)>,
    pub(super) servers: Vec<(PathBuf, PathBuf)>,
    pub(super) items: HashMap<PathBuf, Option<FileId>>,
    // Mount points of a server that are selected or hold what is, each with the path it was found at.
    pub(super) roots: HashMap<PathBuf, PathBuf>,
    // The items and names in server folders. A mount that covers one later leaves the folder's own mount as it was.
    pub(super) leaves: Vec<PathBuf>,
    // The mounts as they were compared. A server that takes one of these places later is another one.
    pub(super) table: Option<Arc<MountTable>>,
}

// What the write does in each folder it names.
#[derive(Default)]
struct Plan<'p>(HashMap<&'p Path, Want<'p>>);

impl<'p> Plan<'p> {
    fn folder(&mut self, folder: &'p Path) -> Result<&mut Want<'p>, ()> {
        if self.0.len() >= MAX_FOLDERS && !self.0.contains_key(folder) {
            return Err(());
        }
        Ok(self.0.entry(folder).or_insert_with(|| Want { parent: Some(folder), ..Want::default() }))
    }

    fn items(&mut self, items: impl IntoIterator<Item = &'p PathBuf>) -> Result<(), ()> {
        for item in items {
            // A closing "/" or "/." follows a link, and one on a server is never read here.
            if has_trailing_follow(item) {
                return Err(());
            }
            let (folder, name) = (item.parent().ok_or(())?, item.file_name().ok_or(())?);
            self.folder(folder)?.items.push(name);
        }
        Ok(())
    }

    fn whole(&mut self, folder: &'p Path) -> Result<(), ()> {
        self.folder(folder)?.starts.push(String::new());
        Ok(())
    }

    // Answers the actions, and where they stand while their names still lead there.
    fn resolve<'t>(self, table: &'t MountTable) -> Result<(Vec<Act<'t>>, Stand), ()> {
        let (mut acts, mut stand) = (Vec::with_capacity(self.0.len()), Stand::default());
        for (shown, want) in self.0 {
            let mut act = Act::resolve(want, table)?;
            stand.items.extend(act.items.drain(..).map(|(name, id)| (shown.join(name), id)));
            stand.roots.extend(act.roots.drain(..).map(|(name, at)| (shown.join(name), at)));
            stand.leaves.append(&mut act.leaves);
            if let Some(local) = &act.local {
                stand.folders.push((shown.to_path_buf(), local.id));
                stand.folders.push((local.canon.clone(), local.id));
            }
            if let Some(remote) = &act.remote {
                // A local mount below a server is no folder of that server, so nothing can hold it there.
                let mount = table.scope_enclosing(&remote.path).filter(|mount| mount.can_wedge()).ok_or(())?;
                if mount.scope_at_root(&remote.path) {
                    stand.roots.insert(shown.to_path_buf(), remote.path.clone());
                } else {
                    stand.servers.push((shown.to_path_buf(), remote.path.clone()));
                }
            }
            acts.push(act);
        }
        Ok((acts, stand))
    }
}

pub(crate) fn admit_items(ops: &Ops, items: &[PathBuf]) -> Result<Option<Stand>, ()> {
    admit(ops, items, |plan| plan.items(items), None)
}

pub(crate) fn admit_trash(ops: &Ops, items: &[PathBuf]) -> Result<Option<Stand>, ()> {
    admit(ops, items, |plan| plan.items(items), Some(items))
}

pub(crate) fn admit_duplicate(ops: &Ops, items: &[PathBuf], path: &Path) -> Result<Option<Stand>, ()> {
    admit(ops, items, |plan| {
        plan.items(items)?;
        let starts = COPY_NUMBERS.map(|n| copy_start(path, n));
        let folder = plan.folder(path.parent().ok_or(())?)?;
        for start in starts {
            folder.starts.push(start?);
        }
        Ok(())
    }, None)
}

pub(crate) fn admit_link(ops: &Ops, items: &[PathBuf], dest: &Path, answer: &Ask) -> Result<Option<Stand>, ()> {
    let replaces = answer.clone().policy(None, dest).can_replace();
    let replaced: Vec<PathBuf> = if replaces {
        items.iter().filter_map(|item| item.file_name()).map(|name| dest.join(name)).collect()
    } else {
        Vec::new()
    };
    admit(ops, items, |plan| {
        plan.items(items)?;
        // An answered question may land any name here, so the folder counts as a whole.
        if answer.word.is_some() || answer.inner.is_some() || answer.fat.is_some() {
            return plan.whole(dest);
        }
        let names: Vec<&OsStr> = items.iter().map(|item| item.file_name().ok_or(())).collect::<Result<_, _>>()?;
        plan.folder(dest)?.names.extend(names);
        Ok(())
    }, replaces.then_some(&replaced))
}

fn admit<'p>(
    ops: &Ops,
    items: &'p [PathBuf],
    fill: impl FnOnce(&mut Plan<'p>) -> Result<(), ()>,
    trashed: Option<&[PathBuf]>,
) -> Result<Option<Stand>, ()> {
    if !active(ops) {
        return Ok(None);
    }
    if items.is_empty() {
        return Err(());
    }
    let table = mount_table().map_err(|_| ())?;
    if !table.scope_ready() {
        return Err(());
    }
    let mut plan = Plan::default();
    fill(&mut plan)?;
    let (mut acts, mut stand) = plan.resolve(&table)?;
    acts.extend(linked(&acts, &table)?);
    if let Some(trashed) = trashed {
        let home = crate::backend::hometrash::home_trash_root().ok_or(())?;
        let scope = roots::trash_scope_in(trashed, home, Vec::new(), &table);
        let mut plan = Plan::default();
        plan.items(&scope.sources[trashed.len()..])?;
        scope.targets.iter().try_for_each(|root| plan.whole(root))?;
        let (more, around) = plan.resolve(&table)?;
        acts.extend(more);
        // Trash makes and opens its folder on a server itself, one name at a time.
        stand.folders.extend(around.folders);
    }
    let below = nested(&acts, &table)?;
    acts.extend(below);
    pass(ops, acts, &table)?;
    #[cfg(test)]
    super::round2_tests::handoff();
    stand.table = Some(table);
    Ok(Some(stand))
}

// A selected link counts with every link after it and with what the last one leads to.
fn linked<'t>(acts: &[Act<'_>], table: &'t MountTable) -> Result<Vec<Act<'t>>, ()> {
    let links: Vec<&PathBuf> = acts.iter().flat_map(|act| &act.links).collect();
    if links.len() > MAX_LINKED {
        return Err(());
    }
    let (mut found, mut more) = (HashSet::new(), Vec::new());
    for link in links {
        match walk_path(link, table)? {
            Walk::Local { hops, .. } => {
                // A walk that ends at "/" names no last folder.
                if look(hops.last().ok_or(())?, false)?.is_some_and(|last| last.is_symlink()) {
                    return Err(());
                }
                found.extend(hops);
            }
            Walk::Remote { mount, mut hops, .. } => {
                hops.pop();
                found.extend(hops);
                more.push(Act::server(mount));
            }
        }
    }
    let mut plan = Plan::default();
    plan.items(&found)?;
    more.extend(plan.resolve(table)?.0);
    Ok(more)
}

// A mount below something the write takes whole shows folders that a job may use under another name.
fn nested<'t>(acts: &[Act<'_>], table: &'t MountTable) -> Result<Vec<Act<'t>>, ()> {
    let mut below = Vec::new();
    for (mount, _) in table.scope_mounts() {
        if !acts.iter().any(|act| act.carries(mount.mount())) {
            continue;
        }
        if mount.is_autofs() || mount.scope_can_project() || below.len() >= MAX_FOLDERS {
            return Err(());
        }
        below.push(if mount.can_wedge() {
            Act::server(RemoteKey::on_mount(mount.mount(), Some(mount)))
        } else {
            Act::folder(mount.mount(), table)?
        });
    }
    Ok(below)
}

// How each copy of this length starts: the name up to its " copy", where the number and the extension follow.
fn copy_start(path: &Path, number: usize) -> Result<String, ()> {
    let name: OsString = crate::backend::ops::copy_name(path, "copy", number).ok_or(())?;
    let name = name.to_str().ok_or(())?;
    let end = name.find(" copy").ok_or(())? + " copy".len();
    norm_name(OsStr::new(&name[..end])).ok_or(())
}

impl Stand {
    // The proof for a write that keeps no scope of its own.
    pub(crate) fn over(stand: Option<Self>, items: &[PathBuf]) -> Proof {
        match stand {
            Some(mut stand) => {
                // An item spelled as a folder is used as one, so it must be held as well.
                let spelled = items.iter().filter(|item| has_trailing_follow(item));
                stand.servers.extend(spelled.map(|item| (item.clone(), item.clone())));
                Proof::over(&[], items).standing(Some(stand))
            }
            None => Proof::default(),
        }
    }

    // Whether each server folder and each name in one is on the mount it was compared on, in the table its proof was
    // built with.
    pub(super) fn same_mounts(&self, now: Option<&MountTable>) -> bool {
        let same = |at: &PathBuf| {
            let was = self.table.as_ref().and_then(|table| table.scope_enclosing(at));
            was.zip(now.and_then(|now| now.scope_enclosing(at))).is_some_and(|(was, now)| was.is_still(now))
        };
        // The gate already compared the names with this very table when nothing was mounted since.
        let same_table = self.table.as_deref().zip(now).is_some_and(|(was, now)| std::ptr::eq(was, now));
        let leaves = if same_table { &[][..] } else { &self.leaves[..] };
        self.servers.iter().map(|(_, at)| at).chain(self.roots.values()).chain(leaves).all(same)
    }

    // Whether `meta` is the item that was compared with the job: the same local item, the checked mount itself, or what
    // the folder checked on a server has there. An item with more than `names` names may be one the job uses.
    pub(super) fn has(&self, item: &Path, meta: &Metadata, names: u64, folder: impl Fn(&Path) -> Option<Arc<DestDir>>) -> bool {
        let id = (meta.dev(), meta.ino());
        let ours = if let Some(was) = self.items.get(item) {
            *was == Some(id)
        } else if self.roots.contains_key(item) {
            folder(item).is_some_and(|root| root.has_id(id))
        } else {
            let held = item.parent().and_then(folder).zip(item.file_name());
            // Looked up on the folder's own mount, so an item opened through a mount that covers it is another one.
            let there = held.and_then(|(held, leaf)| leaf_in(&held, leaf));
            there.is_some_and(|there| {
                let (there, made) = (ItemIdentity::record(&there), ItemIdentity::record(meta));
                // sshfs numbers a new hard link anew.
                there.same_item(&made) || (names > 1 && there.renumbered(&made, &mount_body()))
            })
        };
        ours && (meta.is_dir() || meta.nlink() <= names)
    }
}
