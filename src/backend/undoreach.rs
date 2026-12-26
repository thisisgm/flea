// The folders and files a write changes, and the reads that must not run ahead of it.
use crate::backend::mountinfo::ByParent;
use crate::backend::proto::Request;
use crate::backend::state::State as Shown;
use crate::backend::undo::Step;
use crate::json::field_str;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_SCOPE_ITEMS: usize = 256;

#[derive(Default)]
pub(crate) struct Scope {
    parents: BTreeSet<PathBuf>,
    items: Vec<PathBuf>,
    // The servers a write names, because writes on one server keep their order even in different folders.
    mounts: Vec<PathBuf>,
}

// Unknown paths touch everything, which is what a request behind a waiting undo needs.
pub(super) static ANYWHERE: Scope = Scope {
    parents: BTreeSet::new(),
    items: Vec::new(),
    mounts: Vec::new(),
};

impl Scope {
    // Every write a worker holds on a server: the paths it changes, each with its folder and its own server.
    pub(crate) fn on_server<'a>(
        mount: &Path,
        paths: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Scope {
        let mut scope = Scope::default();
        scope.mounts.push(mount.to_path_buf());
        let mut servers = crate::backend::iomount::mount_table()
            .ok()
            .map(ByParent::new);
        for path in paths {
            scope.record(path);
            if let Some(servers) = &mut servers {
                scope.record_mounts(path, servers);
            }
        }
        scope
    }

    // A write into a folder that names its new item only once the worker has made it.
    pub(crate) fn into_folder(mount: &Path, folder: &Path) -> Scope {
        let mut scope = Scope::on_server(mount, []);
        scope.record_dir(folder);
        scope
    }

    pub(super) fn record(&mut self, path: &Path) {
        if let Some(parent) = path.parent()
            && !self.parents.contains(parent)
        {
            self.parents.insert(parent.to_path_buf());
        }
        self.record_item(path);
    }

    pub(super) fn record_dir(&mut self, dir: &Path) {
        self.parents.insert(dir.to_path_buf());
        self.record_item(dir);
    }

    fn record_item(&mut self, path: &Path) {
        if self.items.len() < MAX_SCOPE_ITEMS && !self.items.iter().any(|p| p == path) {
            self.items.push(path.to_path_buf());
        }
    }

    // A link counts on its own server and on the one it points at.
    pub(super) fn record_mounts(&mut self, path: &Path, servers: &mut ByParent) {
        servers.collect_remote_mounts(path, false, &mut self.mounts);
        servers.collect_remote_mounts(path, true, &mut self.mounts);
    }

    pub(crate) fn of_steps(steps: &[Step]) -> Scope {
        let mut scope = Scope::default();
        for step in steps {
            match step {
                Step::Moved { from, to, .. } => {
                    scope.record(from);
                    scope.record(to);
                }
                Step::Copied { to, .. } if crate::backend::undo::list::is_list(step) => {
                    scope.record_dir(to);
                }
                Step::Copied { to, .. } => scope.record(to),
                Step::MadeDir { path, .. }
                | Step::MadeFile { path, .. }
                | Step::Created { path, .. }
                | Step::RemovedEmptyDir { path, .. }
                | Step::Linked { path, .. }
                | Step::Mode { path, .. }
                | Step::Tags { path, .. } => scope.record(path),
                Step::Trashed(entry) => scope.record(&entry.original),
                Step::Barrier => {}
            }
        }
        scope
    }

    fn is_empty(&self) -> bool {
        self.parents.is_empty() && self.items.is_empty()
    }

    fn is_cut(&self) -> bool {
        self.items.len() >= MAX_SCOPE_ITEMS
    }

    // An empty/unknown scope fails closed so reads never race an undo whose paths are unknown.
    pub(super) fn touches(&self, path: &Path) -> bool {
        self.is_empty()
            || self.parents.contains(path)
            || self
                .items
                .iter()
                .any(|item| path == item || path.starts_with(item))
            // Past the cap the items are incomplete, so anything below a touched folder counts.
            || (self.is_cut() && path.ancestors().any(|above| self.parents.contains(above)))
    }

    fn overlaps_tree(&self, root: &Path) -> bool {
        self.is_empty()
            || self
                .parents
                .iter()
                .any(|p| p.starts_with(root) || root.starts_with(p))
            || self
                .items
                .iter()
                .any(|p| p.starts_with(root) || root.starts_with(p))
    }

    // Past the cap the folders stand in for the items left out.
    fn named(&self) -> impl Iterator<Item = &PathBuf> {
        let folders = self.is_cut().then_some(&self.parents);
        self.items.iter().chain(folders.into_iter().flatten())
    }

    // True when two writes share a server or a file, so the later one must not run first.
    pub(super) fn meets(&self, other: &Scope) -> bool {
        self.is_empty()
            || other.is_empty()
            || self.mounts.iter().any(|mount| other.mounts.contains(mount))
            || self
                .named()
                .any(|a| other.named().any(|b| a.starts_with(b) || b.starts_with(a)))
    }
}

// The writes a new request was sent behind.
pub(super) struct Ahead<'a>(pub(super) Vec<&'a Scope>);

impl Ahead<'_> {
    pub(super) fn meets(&self, scope: &Scope) -> bool {
        self.0.iter().any(|ahead| ahead.meets(scope))
    }

    pub(super) fn touches(&self, path: &Path) -> bool {
        self.0.iter().any(|ahead| ahead.touches(path))
    }

    pub(super) fn touches_text(&self, raw: &str) -> bool {
        self.touches(&flea::bytename::view(raw))
    }

    // A list also draws every folder open in place under it, whatever the request itself names.
    fn touches_list(&self, raw: &str, st: &Shown) -> bool {
        let base = flea::bytename::view(raw);
        self.touches(&base)
            || (!st.outline.disabled
                && st
                    .outline
                    .open
                    .iter()
                    .any(|child| child.starts_with(&base) && self.touches(child)))
    }

    pub(super) fn touches_search(&self, root: &Path) -> bool {
        self.0.iter().any(|ahead| ahead.overlaps_tree(root))
    }

    // True when a read would answer from files that a write ahead of it still changes.
    pub(super) fn reads(&self, request: &Request, line: &str, st: &Shown) -> bool {
        match request {
            Request::List { path, .. } => self.touches_list(path, st),
            Request::SearchQuery { .. } => st
                .search_session
                .as_ref()
                .is_some_and(|session| self.touches_search(&session.scope)),
            Request::SearchOpen { path, folder, .. } => {
                self.touches_search(&flea::bytename::view(path))
                    || (!folder.is_empty() && self.touches_text(folder))
            }
            Request::Search { path, .. } => self.touches_search(&flea::bytename::view(path)),
            Request::SearchContents { .. } => field_str(line, "path")
                .filter(|p| !p.is_empty())
                .is_some_and(|p| self.touches_search(&flea::bytename::view(&p))),
            Request::ListPaths { paths, .. } => paths.iter().any(|p| self.touches_text(p)),
            Request::Locate { path } | Request::Peek { path, .. } => self.touches_text(path),
            Request::Outline {
                undo: false,
                settle,
                ..
            } => settle.is_empty() && self.touches(&st.base),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "undoreach_tests.rs"]
mod tests;
