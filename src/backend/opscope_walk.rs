// Local-only path walk and directory resolution for opscope; never touches behind a remote mount.
use crate::backend::mountinfo::{MountRef, MountTable};
pub(super) use crate::backend::mountinfo::fold_name as norm_name;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

pub(super) type FileId = (u64, u64);
// The kernel's own limit on links in one path.
const MAX_LINKS: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RemoteKey {
    pub(super) mount: PathBuf,
    pub(super) opaque: bool,
    device: Option<u64>,
    gvfs_share: bool,
    export: Option<(String, String)>,
}

impl RemoteKey {
    pub(super) fn of(path: &Path, table: &MountTable) -> Self {
        Self::on_mount(path, table.enclosing_lexical(path).filter(|e| e.can_wedge()))
    }

    pub(super) fn on_mount(path: &Path, entry: Option<MountRef<'_>>) -> Self {
        let share = crate::backend::extclass::gvfs_root(path);
        let gvfs_share = share.is_some();
        let mount = share.unwrap_or_else(|| entry.map_or(Path::new("/"), MountRef::mount).to_path_buf());
        let export = entry.and_then(|e| {
            let src = e.source();
            let generic = gvfs_share || src.is_empty()
                || e.fstype() == "autofs"
                || matches!(src, "none" | "gvfsd-fuse" | "portal" | "fuse" | "fusectl");
            (!generic).then(|| (e.fstype().to_string(), src.to_string()))
        });
        Self {
            mount,
            opaque: entry.is_some_and(MountRef::scope_can_project),
            device: entry.and_then(MountRef::scope_device),
            gvfs_share,
            export,
        }
    }

    pub(super) fn overlaps(&self, other: &Self) -> bool {
        self.mount == other.mount
            || self.mount.starts_with(&other.mount)
            || other.mount.starts_with(&self.mount)
            || (self.device.is_some() && self.device == other.device
                && !(self.gvfs_share && other.gvfs_share))
            || (self.export.is_some() && self.export == other.export)
    }
}

pub(super) struct Local<'a> {
    pub(super) id: FileId,
    pub(super) canon: PathBuf,
    pub(super) chain: Vec<FileId>,
    pub(super) mount: MountRef<'a>,
    pub(super) trail: Vec<PathBuf>,
}

pub(super) enum Place<'a> {
    Local(Local<'a>),
    Remote(Remote),
}

pub(super) struct Remote {
    pub(super) key: RemoteKey,
    pub(super) chain: Vec<FileId>,
    pub(super) path: PathBuf,
    // Every link followed and every folder left again through "..", spelled where each one sits.
    pub(super) trail: Vec<PathBuf>,
}

pub(super) enum Walk {
    Local {
        chain: Vec<FileId>,
        hops: Vec<PathBuf>,
        detours: Vec<PathBuf>,
    },
    Remote {
        mount: RemoteKey,
        chain: Vec<FileId>,
        hops: Vec<PathBuf>,
        detours: Vec<PathBuf>,
    },
}

#[cfg(test)]
thread_local! {
    pub(super) static RESOLVE_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FORBID_PROBE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn set_forbid_probe(prefix: Option<PathBuf>) {
    FORBID_PROBE.with(|slot| *slot.borrow_mut() = prefix);
}

#[cfg(test)]
fn check_probe(path: &Path) {
    super::round8_tests::probed(path);
    PROBES.with(|n| n.set(n.get() + 1));
    FORBID_PROBE.with(|slot| {
        if let Some(prefix) = slot.borrow().as_ref() {
            assert!(!path.starts_with(prefix), "probed beneath forbidden prefix {}: {}", prefix.display(), path.display());
        }
    });
}

pub(super) fn resolve_dir<'a>(raw: &Path, table: &'a MountTable) -> Result<Place<'a>, ()> {
    #[cfg(test)]
    RESOLVE_CALLS.with(|c| c.set(c.get() + 1));
    let (walk_chain, trail) = match walk_path(raw, table)? {
        Walk::Remote { mount, chain, mut hops, detours } => {
            let path = hops.pop().ok_or(())?;
            hops.extend(detours);
            return Ok(Place::Remote(Remote { key: mount, chain, path, trail: hops }));
        }
        Walk::Local { chain, mut hops, detours } => {
            hops.extend(detours);
            (chain, hops)
        }
    };
    #[cfg(test)]
    check_probe(raw);
    let canon = raw.canonicalize().map_err(|_| ())?;
    if table.is_autofs(&canon) {
        return Err(());
    }
    if table.is_remote_raw(&canon) {
        return Err(());
    }
    let mount = table
        .enclosing_raw(&canon)
        .filter(|m| m.scope_has_coordinates())
        .ok_or(())?;
    let (mut chain, mut known) = (Vec::new(), HashSet::new());
    for anc in canon.ancestors().chain(raw.ancestors()) {
        if table.is_autofs(anc) {
            return Err(());
        }
        push_new(lstat_id(anc, anc == canon)?.ok_or(())?, &mut chain, &mut known);
    }
    for id in walk_chain {
        push_new(id, &mut chain, &mut known);
    }
    Ok(Place::Local(Local {
        id: *chain.first().ok_or(())?,
        canon,
        chain,
        mount,
        trail,
    }))
}

// The order is kept for the folder itself, which comes first; the set answers whether an identity is new.
fn push_new(id: FileId, ids: &mut Vec<FileId>, known: &mut HashSet<FileId>) {
    #[cfg(test)]
    super::round7_tests::identity_check();
    if known.insert(id) {
        ids.push(id);
    }
}

// Follows links from the root down, collecting every local component and link visited without ever reading behind a remote mount.
pub(super) fn walk_path(raw: &Path, table: &MountTable) -> Result<Walk, ()> {
    raw.is_absolute().then_some(()).ok_or(())?;
    let (mut at, mut rest, mut links) = (PathBuf::from("/"), raw.to_path_buf(), 0);
    let (mut chain, mut hops, mut detours) = (Vec::new(), Vec::new(), Vec::new());
    let (mut left, mut known) = (HashSet::new(), HashSet::new());
    loop {
        let mut parts = rest.components();
        let Some(part) = parts.next() else {
            if at != Path::new("/") && !hops.contains(&at) {
                hops.push(at);
            }
            return Ok(Walk::Local { chain, hops, detours });
        };
        let after = parts.as_path().to_path_buf();
        let check_link = match part {
            Component::RootDir => {
                at = PathBuf::from("/");
                false
            }
            Component::CurDir => {
                rest = after;
                continue;
            }
            Component::ParentDir => {
                #[cfg(test)]
                super::round6_tests::detour_check();
                if left.insert(at.clone()) {
                    detours.push(at.clone());
                }
                at.pop();
                rest = after;
                continue;
            }
            Component::Normal(name) => {
                at.push(name);
                true
            }
            Component::Prefix(_) => {
                at.push(part.as_os_str());
                false
            }
        };
        if table.is_autofs(&at) {
            return Err(());
        }
        if table.is_remote_raw(&at) {
            if after.components().any(|c| c == Component::ParentDir) {
                return Err(());
            }
            let full = at.join(after);
            if table.is_autofs(&full) {
                return Err(());
            }
            let mount = RemoteKey::of(&full, table);
            hops.push(full);
            return Ok(Walk::Remote { mount, chain, hops, detours });
        }
        if let Some(id) = lstat_id(&at, false)? {
            push_new(id, &mut chain, &mut known);
        }
        rest = if check_link {
            #[cfg(test)]
            check_probe(&at);
            match std::fs::read_link(&at) {
                Ok(target) => {
                    if links >= MAX_LINKS {
                        return Err(());
                    }
                    links += 1;
                    if !hops.contains(&at) {
                        hops.push(at.clone());
                    }
                    at.pop();
                    target.join(after)
                }
                Err(_) => after,
            }
        } else {
            after
        };
    }
}

// Whether a selected item, spelled through its resolved folder, is a link; one on a server is never read here, so it answers None.
pub(super) fn is_link(item: &Path, table: &MountTable) -> Result<Option<bool>, ()> {
    if table.is_autofs(item) {
        return Err(());
    }
    if table.is_remote_raw(item) {
        // A mount point is a folder, whatever server it leads to.
        return Ok(table.scope_enclosing(item).is_some_and(|mount| mount.scope_at_root(item)).then_some(false));
    }
    #[cfg(test)]
    check_probe(item);
    match item.symlink_metadata() {
        Ok(m) => Ok(Some(m.is_symlink())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Some(false)),
        Err(_) => Err(()),
    }
}

pub(super) fn is_remote_or_present(path: &Path, table: &MountTable) -> bool {
    if table.is_autofs(path) {
        return true;
    }
    match walk_path(path, table) {
        Ok(Walk::Local { .. }) => {
            #[cfg(test)]
            check_probe(path);
            path.symlink_metadata().is_ok()
        }
        Ok(Walk::Remote { .. }) | Err(()) => true,
    }
}

#[cfg(test)]
pub(super) fn remote_of(raw: &Path, table: &MountTable) -> Option<PathBuf> {
    match walk_path(raw, table) {
        Ok(Walk::Remote { mount, .. }) => Some(mount.mount),
        _ => None,
    }
}

pub(super) fn lstat_id(path: &Path, single: bool) -> Result<Option<FileId>, ()> {
    Ok(look(path, single)?.map(|m| (m.dev(), m.ino())))
}

// What has this name now. A file with a second name may be one a job uses under the other.
pub(super) fn look(path: &Path, single: bool) -> Result<Option<Metadata>, ()> {
    #[cfg(test)]
    check_probe(path);
    match std::fs::symlink_metadata(path) {
        Ok(m) if single && !m.is_dir() && m.nlink() > 1 => Err(()),
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

pub(super) fn normal_leaf(name: &str) -> Option<&OsStr> {
    let mut c = (!name.contains('\0')).then(|| Path::new(name).components())?;
    match (c.next(), c.next()) {
        (Some(Component::Normal(l)), None) => Some(l),
        _ => None,
    }
}
