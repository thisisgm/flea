use super::{enclosing, MountRef, MountTable};
use crate::mount_fields::{parse_borrowed, unescape_path};
use flea::mount_table::Ahead;
use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(test)]
thread_local! {
    static LINK_READS: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn os_read_link(path: &Path) -> io::Result<PathBuf> {
    #[cfg(test)]
    LINK_READS.with(|reads| reads.borrow_mut().push(path.to_path_buf()));
    std::fs::read_link(path)
}

#[cfg(test)]
pub(crate) fn test_reset_link_reads() {
    LINK_READS.with(|reads| reads.borrow_mut().clear());
}

#[cfg(test)]
pub(crate) fn test_link_reads() -> Vec<PathBuf> {
    LINK_READS.with(|reads| reads.borrow().clone())
}

pub(crate) fn has_trailing_follow(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    bytes.len() > 1 && (bytes.ends_with(b"/") || bytes.ends_with(b"/.") || bytes.ends_with(b"/.."))
}

pub(super) fn resolve_spelled<'a>(
    path: &'a Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
) -> Cow<'a, Path> {
    match crate::backend::opsreq::destdir::spelled(path) {
        Cow::Borrowed(p) => flea::mount_table::resolve_to_mount(p, stop, os_read_link),
        Cow::Owned(p) => match flea::mount_table::resolve_to_mount(&p, stop, os_read_link) {
            Cow::Borrowed(_) => Cow::Owned(p),
            Cow::Owned(resolved) => Cow::Owned(resolved),
        },
    }
}

pub(super) fn resolve_nofollow_spelled<'a>(
    path: &'a Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
) -> Cow<'a, Path> {
    if has_trailing_follow(path) {
        return resolve_spelled(path, stop);
    }
    let spelled = crate::backend::opsreq::destdir::spelled(path);
    let (Some(parent), Some(name)) = (spelled.parent(), spelled.file_name()) else {
        return match spelled {
            Cow::Borrowed(p) => flea::mount_table::resolve_to_mount(p, stop, os_read_link),
            Cow::Owned(p) => match flea::mount_table::resolve_to_mount(&p, stop, os_read_link) {
                Cow::Borrowed(_) => Cow::Owned(p),
                Cow::Owned(resolved) => Cow::Owned(resolved),
            },
        };
    };
    match flea::mount_table::resolve_to_mount(parent, stop, os_read_link) {
        Cow::Borrowed(_) => spelled,
        Cow::Owned(mut resolved_parent) => {
            resolved_parent.push(name);
            Cow::Owned(resolved_parent)
        }
    }
}

pub(super) fn resolve_under(
    resolved_base: &Path,
    tail: &Path,
    stop: impl Fn(&Path, &Ahead<'_>) -> bool,
) -> PathBuf {
    flea::mount_table::resolve_under_mount(resolved_base, tail, stop, os_read_link)
}

pub(crate) fn body_has_mounts(body: &str) -> bool {
    body.lines().any(|line| parse_borrowed(line).is_some())
}

pub(super) fn enclosing_raw_in_body<'a>(
    path: &Path,
    body: &'a str,
) -> Option<(usize, crate::mount_fields::RawMount<'a>)> {
    let mut best: Option<(usize, crate::mount_fields::RawMount<'a>)> = None;
    for raw in body.lines().filter_map(parse_borrowed) {
        let mount = unescape_path(raw.mount_escaped);
        if !path.starts_with(mount.as_ref()) {
            continue;
        }
        let depth = mount.components().count();
        if best.as_ref().is_none_or(|(old, _)| depth >= *old) {
            best = Some((depth, raw));
        }
    }
    best
}

pub(crate) fn stops_in_body(at: &Path, ahead: &Ahead<'_>, body: &str) -> bool {
    if crate::backend::extclass::gvfs_class(at).is_some() {
        return true;
    }
    let Some((depth, raw)) = enclosing_raw_in_body(at, body) else {
        return false;
    };
    if crate::backend::netfs::can_wedge(raw.fstype) {
        return true;
    }
    if !flea::mount_table::is_autofs(raw.fstype) {
        return false;
    }
    let candidate = ahead.normal_path();
    !enclosing_raw_in_body(&candidate, body).is_some_and(|(deeper, d_raw)| {
        deeper > depth
            && !crate::backend::netfs::can_wedge(d_raw.fstype)
            && !flea::mount_table::is_autofs(d_raw.fstype)
    })
}

pub(super) fn stops_in_mounts(at: &Path, ahead: &Ahead<'_>, mounts: &[(PathBuf, String)]) -> bool {
    if crate::backend::extclass::gvfs_class(at).is_some() {
        return true;
    }
    let Some((mount, kind)) = enclosing(at, mounts) else {
        return false;
    };
    if crate::backend::netfs::can_wedge(kind) {
        return true;
    }
    if !flea::mount_table::is_autofs(kind) {
        return false;
    }
    let depth = mount.components().count();
    let candidate = ahead.normal_path();
    !enclosing(&candidate, mounts).is_some_and(|(d_mount, d_kind)| {
        d_mount.components().count() > depth
            && !crate::backend::netfs::can_wedge(d_kind)
            && !flea::mount_table::is_autofs(d_kind)
    })
}

fn has_ro(options: &str) -> bool {
    options.split(',').any(|option| option == "ro")
}

pub(crate) fn is_read_only_nofollow_in(path: &Path, body: &str) -> bool {
    if let Some(table) = crate::backend::iomount::cached_table_for(body) {
        let resolved = table.resolve_nofollow(path);
        return table
            .enclosing_raw(&resolved)
            .is_some_and(|e| has_ro(e.raw_options()) || has_ro(e.super_options()));
    }
    let resolved = super::resolve_nofollow_in(path, body);
    enclosing_raw_in_body(&resolved, body)
        .is_some_and(|(_, raw)| has_ro(raw.raw_options) || has_ro(raw.super_options))
}

struct ParentInfo {
    resolved: PathBuf,
    mount: PathBuf,
    remote: bool,
    check_child: Option<bool>,
}

fn push_unique(out: &mut Vec<PathBuf>, mount: &Path) {
    if !out.iter().any(|seen| seen.as_path() == mount) { out.push(mount.to_path_buf()); }
}

// The mount and remoteness of many paths, with each folder's links followed once.
pub(crate) struct ByParent {
    table: Arc<MountTable>,
    parents: HashMap<PathBuf, ParentInfo>,
}

impl ByParent {
    pub(crate) fn new(table: Arc<MountTable>) -> Self {
        Self {
            table,
            parents: HashMap::new(),
        }
    }

    pub(crate) fn reads(&self, table: &Arc<MountTable>) -> bool {
        Arc::ptr_eq(&self.table, table)
    }

    pub(crate) fn drop_local(&mut self) {
        self.parents.retain(|_, info| info.remote);
    }

    fn ensure_parent(&mut self, parent: &Path) {
        if self.parents.contains_key(parent) { return; }
        let resolved = self.table.resolve_path(parent).into_owned();
        let (mount, remote) = self.table.classify_resolved(&resolved);
        self.parents.insert(parent.to_path_buf(), ParentInfo { resolved, mount: mount.into_owned(), remote, check_child: None });
    }

    fn needs_child_check(&self, resolved: &Path, remote: bool) -> bool {
        if crate::backend::extclass::gvfs_class(resolved).is_none()
            && crate::backend::extclass::gvfs_class(&resolved.join("_")).is_some()
        {
            return true;
        }
        if remote {
            self.table.mounts().any(|e| e.mount() != resolved && e.mount().starts_with(resolved))
        } else {
            self.table.mounts().any(|e| e.can_wedge() && e.mount().starts_with(resolved))
        }
    }

    pub(crate) fn classify(&mut self, path: &Path) -> (PathBuf, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return (root, true);
        }
        let spelled = crate::backend::opsreq::destdir::spelled(path);
        let (Some(parent), Some(name)) = (spelled.parent(), spelled.file_name()) else {
            let (mount, remote) = self.table.classify_io(path);
            return (mount.into_owned(), remote);
        };
        self.ensure_parent(parent);
        let info = &self.parents[parent];
        // Nothing below a server is read, unless another mount sits right there.
        if info.remote && !self.table.has_mount_at(&info.resolved.join(name)) {
            return (info.mount.clone(), true);
        }
        let (mount, remote) = self.table.classify_under(&info.resolved, Path::new(name));
        (mount.into_owned(), remote)
    }

    // Classifies path without reading a final link unless trailing syntax forces it, resolving each parent once.
    pub(crate) fn classify_nofollow(&mut self, path: &Path) -> (PathBuf, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return (root, true);
        }
        if has_trailing_follow(path) {
            return self.classify(path);
        }
        let spelled = crate::backend::opsreq::destdir::spelled(path);
        let (Some(parent), Some(name)) = (spelled.parent(), spelled.file_name()) else {
            let (mount, remote) = self.table.classify_io_nofollow(path);
            return (mount.into_owned(), remote);
        };
        self.ensure_parent(parent);
        let info = &self.parents[parent];
        let child = info.resolved.join(name);
        if info.remote && !self.table.has_mount_at(&child) {
            return (info.mount.clone(), true);
        }
        let (mount, remote) = self.table.classify_resolved(&child);
        (mount.into_owned(), remote)
    }

    // Collects distinct remote mounts holding or below path, resolving each parent once and the leaf only when asked.
    pub(crate) fn collect_remote_mounts(&mut self, path: &Path, follow_leaf: bool, out: &mut Vec<PathBuf>) {
        let follow_leaf = follow_leaf || has_trailing_follow(path);
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            let resolved = self.table.resolve_path(path);
            self.push_remote_for_resolved(&resolved, out);
            return;
        };
        if !self.parents.get(parent).is_some_and(|info| info.check_child.is_some()) {
            self.ensure_parent(parent);
            let check = self.needs_child_check(&self.parents[parent].resolved, self.parents[parent].remote);
            if let Some(info) = self.parents.get_mut(parent) { info.check_child = Some(check); }
        }
        let info = &self.parents[parent];
        let check_child = info.check_child.unwrap_or(true);
        if info.remote && !check_child { return push_unique(out, &info.mount); }
        if !follow_leaf {
            if !info.remote && !check_child { return; }
            return self.push_remote_for_resolved(&info.resolved.join(name), out);
        }
        let target = resolve_under(&info.resolved, Path::new(name), |next, ahead| self.table.stops_link_walk(next, ahead));
        self.push_remote_for_resolved(&target, out);
    }

    fn push_remote_for_resolved(&self, resolved: &Path, out: &mut Vec<PathBuf>) {
        let (mount, remote) = self.table.classify_resolved(resolved);
        if remote { push_unique(out, mount.as_ref()); }
        for entry in self.table.mounts() {
            if entry.can_wedge() && entry.mount().starts_with(resolved) { push_unique(out, entry.mount()); }
        }
    }
}

impl MountTable {
    pub(crate) fn stops_link_walk(&self, at: &Path, ahead: &Ahead<'_>) -> bool {
        if crate::backend::extclass::gvfs_class(at).is_some() {
            return true;
        }
        let Some(entry) = self.enclosing_raw(at) else {
            return false;
        };
        if entry.can_wedge() {
            return true;
        }
        if !entry.is_autofs() {
            return false;
        }
        let candidate = ahead.normal_path();
        !self
            .enclosing_raw(&candidate)
            .is_some_and(|deeper| deeper.depth() > entry.depth() && !deeper.stops_link_walk())
    }

    pub(crate) fn resolve_path<'a>(&self, path: &'a Path) -> Cow<'a, Path> {
        if self.is_empty() {
            return Cow::Borrowed(path);
        }
        resolve_spelled(path, |next, ahead| self.stops_link_walk(next, ahead))
    }

    pub(crate) fn resolve_nofollow<'a>(&self, path: &'a Path) -> Cow<'a, Path> {
        if self.is_empty() {
            return Cow::Borrowed(path);
        }
        resolve_nofollow_spelled(path, |next, ahead| self.stops_link_walk(next, ahead))
    }

    pub(crate) fn is_remote(&self, path: &Path) -> bool {
        if crate::backend::extclass::gvfs_class(path).is_some() {
            return true;
        }
        let resolved = self.resolve_path(path);
        crate::backend::extclass::gvfs_class(&resolved).is_some()
            || self.enclosing_raw(&resolved).is_some_and(MountRef::can_wedge)
    }

    pub(crate) fn mount_key<'a>(&'a self, path: &Path) -> Cow<'a, Path> {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return Cow::Owned(root);
        }
        let resolved = self.resolve_path(path);
        if let Some(root) = crate::backend::extclass::gvfs_root(&resolved) {
            return Cow::Owned(root);
        }
        self.enclosing_raw(&resolved)
            .map(|entry| Cow::Borrowed(entry.mount()))
            .unwrap_or_else(|| Cow::Borrowed(Path::new("/")))
    }

    pub(crate) fn classify_resolved<'a>(&'a self, resolved: &Path) -> (Cow<'a, Path>, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(resolved) {
            return (Cow::Owned(root), true);
        }
        let gvfs = crate::backend::extclass::gvfs_class(resolved).is_some();
        match self.enclosing_raw(resolved) {
            Some(entry) => (Cow::Borrowed(entry.mount()), gvfs || entry.can_wedge()),
            None => (Cow::Borrowed(Path::new("/")), gvfs),
        }
    }

    pub(crate) fn classify_under<'a>(
        &'a self,
        resolved_base: &Path,
        tail: &Path,
    ) -> (Cow<'a, Path>, bool) {
        if self.is_empty() {
            return self.classify_resolved(&resolved_base.join(tail));
        }
        let resolved = resolve_under(resolved_base, tail, |next, ahead| {
            self.stops_link_walk(next, ahead)
        });
        self.classify_resolved(&resolved)
    }

    // One lookup answering both mount key and remoteness without allocating a PathBuf on local mounts.
    pub(crate) fn classify_io<'a>(&'a self, path: &Path) -> (Cow<'a, Path>, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return (Cow::Owned(root), true);
        }
        let resolved = self.resolve_path(path);
        self.classify_resolved(&resolved)
    }

    pub(crate) fn classify_io_nofollow<'a>(&'a self, path: &Path) -> (Cow<'a, Path>, bool) {
        if let Some(root) = crate::backend::extclass::gvfs_root(path) {
            return (Cow::Owned(root), true);
        }
        let resolved = self.resolve_nofollow(path);
        self.classify_resolved(&resolved)
    }
}

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "resolve_guards_tests.rs"]
mod guards_tests;
