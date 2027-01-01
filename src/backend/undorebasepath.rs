// Ordered path-ownership tracking for recreated redo items.
use super::sym::{DiskLinks, SymlinkView};
use crate::backend::undo::ItemIdentity;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "undorebasecompact.rs"]
mod compact;
#[path = "undorebasepath_ops.rs"]
mod ops;
use compact::Slots;
pub(crate) use compact::{split_path, CompactPath, PathPool};

type DirEntries = HashMap<Arc<OsStr>, Slots>;

#[derive(Default)]
pub(super) struct Recreated {
    pairs: Vec<(CompactPath, ItemIdentity, ItemIdentity)>,
    initial_items: HashSet<(u64, u64, u32)>,
    active: HashMap<Arc<Path>, DirEntries>,
    active_items: HashMap<(u64, u64, u32), usize>,
    ancestors: HashMap<PathBuf, usize>,
    symlinks: SymlinkView,
}

impl Recreated {
    pub(super) fn new<'a>(
        pairs: impl IntoIterator<Item = (&'a Path, &'a ItemIdentity, &'a ItemIdentity)>,
        mut disk: DiskLinks,
    ) -> Self {
        let aliases = disk.take_hardlink_aliases();
        let mut pool = PathPool::default();
        let mut out = Self {
            symlinks: SymlinkView::new(disk),
            ..Self::default()
        };
        for (path, old, new) in pairs {
            out.push_initial(pool.intern(path), old.clone(), new.clone());
        }
        for (path, old, new) in aliases {
            out.push_initial(path, old, new);
        }
        out
    }

    pub(super) fn new_compact<'a>(
        pairs: impl IntoIterator<Item = (&'a CompactPath, &'a ItemIdentity, &'a ItemIdentity)>,
        mut disk: DiskLinks,
    ) -> Self {
        let aliases = disk.take_hardlink_aliases();
        let mut out = Self {
            symlinks: SymlinkView::new(disk),
            ..Self::default()
        };
        for (path, old, new) in pairs {
            out.push_initial(path.clone(), old.clone(), new.clone());
        }
        for (path, old, new) in aliases {
            out.push_initial(path, old, new);
        }
        out
    }

    fn inc_ancestors(&mut self, dir: &Path) {
        for anc in dir.ancestors() {
            *self.ancestors.entry(anc.to_path_buf()).or_default() += 1;
        }
    }

    fn dec_ancestors(&mut self, dir: &Path) {
        for anc in dir.ancestors() {
            if let Some(count) = self.ancestors.get_mut(anc) {
                *count -= 1;
                if *count == 0 {
                    self.ancestors.remove(anc);
                }
            }
        }
    }

    fn insert_dir_entry(&mut self, dir: Arc<Path>, name: Arc<OsStr>, index: usize) {
        if !self.active.contains_key(dir.as_ref()) {
            self.inc_ancestors(&dir);
        }
        let entries = self.active.entry(dir).or_default();
        match entries.get_mut(name.as_ref()) {
            Some(slots) => slots.push(index),
            None => {
                entries.insert(name, Slots::One(index));
            }
        }
    }

    fn push_initial(&mut self, path: CompactPath, old: ItemIdentity, new: ItemIdentity) {
        let dir = match self.symlinks.resolve_dir(path.dir()) {
            Cow::Borrowed(d) if d == path.dir().as_ref() => Arc::clone(path.dir()),
            resolved => self
                .active
                .get_key_value(resolved.as_ref())
                .map(|(k, _)| Arc::clone(k))
                .unwrap_or_else(|| Arc::from(resolved.as_ref())),
        };
        if self
            .active
            .get(dir.as_ref())
            .and_then(|e| e.get(path.name()))
            .and_then(Slots::last)
            .is_some_and(|last| {
                let (_, prev_old, prev_new) = &self.pairs[last];
                *prev_old == old && *prev_new == new
            })
        {
            return;
        }
        let key = old.parts();
        let index = self.pairs.len();
        let name = Arc::clone(path.name());
        self.pairs.push((
            CompactPath {
                dir: Arc::clone(&dir),
                name: Arc::clone(&name),
            },
            old,
            new,
        ));
        self.initial_items.insert(key);
        *self.active_items.entry(key).or_default() += 1;
        self.insert_dir_entry(dir, name, index);
    }

    // Restores initial path ownership and virtual symlink overlay when canonical staging falls back to a full parse.
    pub(super) fn reset(&mut self) {
        self.active.clear();
        self.active_items.clear();
        self.ancestors.clear();
        self.symlinks.reset();
        for index in 0..self.pairs.len() {
            let (dir, name, key) = {
                let (path, old, _) = &self.pairs[index];
                (Arc::clone(path.dir()), Arc::clone(path.name()), old.parts())
            };
            *self.active_items.entry(key).or_default() += 1;
            self.insert_dir_entry(dir, name, index);
        }
    }

    fn drop_slots(
        pairs: &[(CompactPath, ItemIdentity, ItemIdentity)],
        active_items: &mut HashMap<(u64, u64, u32), usize>,
        slots: Slots,
    ) {
        for &index in slots.as_slice() {
            let key = pairs[index].1.parts();
            if let Some(count) = active_items.get_mut(&key) {
                *count -= 1;
                if *count == 0 {
                    active_items.remove(&key);
                }
            }
        }
    }

    pub(super) fn names_initial(&self, item: (u64, u64, u32)) -> bool {
        self.initial_items.contains(&item)
    }
    pub(super) fn names_live(&self, item: (u64, u64, u32)) -> bool {
        self.active_items.contains_key(&item)
    }
    pub(super) fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
    pub(super) fn has_live(&self) -> bool {
        !self.active.is_empty()
    }
    pub(super) fn has_links(&self) -> bool {
        self.symlinks.has_links()
    }
    pub(super) fn has_links_in_dir(&self, dir: &Path) -> bool {
        self.symlinks.has_links_in_dir(dir)
    }
    pub(super) fn resolve_dir<'a>(&self, dir: &'a Path) -> Cow<'a, Path> {
        self.symlinks.resolve_dir(dir)
    }
    #[cfg(test)]
    pub(super) fn live_link_count(&self) -> usize {
        self.symlinks.live_links()
    }
    #[cfg(test)]
    pub(super) fn link_trie_nodes(&self) -> usize {
        self.symlinks.node_count()
    }
    #[cfg(test)]
    pub(super) fn link_trie_retained_bytes(&self) -> usize {
        self.symlinks.retained_bytes()
    }

    pub(super) fn has_active_under(&self, dir: &Path) -> bool {
        let resolved = self.symlinks.resolve_dir(dir);
        self.active.contains_key(resolved.as_ref())
    }

    // Matches at most once at an already parent-resolved (dir, name) so recycled inodes at other paths never match.
    pub(super) fn once_resolved_parts(
        &self,
        resolved_dir: &Path,
        name: &OsStr,
        identity: &mut ItemIdentity,
        matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
    ) -> bool {
        if !self.names_live(identity.parts()) {
            return false;
        }
        let Some(slots) = self
            .active
            .get(resolved_dir)
            .and_then(|entries| entries.get(name))
        else {
            return false;
        };
        let Some(&found) = slots
            .as_slice()
            .iter()
            .rev()
            .find(|&&index| matches(identity, &self.pairs[index].1))
        else {
            return false;
        };
        *identity = self.pairs[found].2.clone();
        true
    }

    pub(super) fn once_parts(
        &self,
        dir: &Path,
        name: &OsStr,
        identity: &mut ItemIdentity,
        matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
    ) -> bool {
        if !self.names_live(identity.parts()) {
            return false;
        }
        let resolved = self.symlinks.resolve_dir(dir);
        self.once_resolved_parts(resolved.as_ref(), name, identity, matches)
    }

    pub(super) fn once_path(
        &self,
        path: &Path,
        identity: &mut ItemIdentity,
        matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
    ) -> bool {
        if !self.names_live(identity.parts()) {
            return false;
        }
        let resolved = self.symlinks.resolve_parent_only(path);
        let (dir, name) = split_path(&resolved);
        self.once_resolved_parts(dir, name, identity, matches)
    }

    // Matches a link's target folder through SymlinkView (zero disk I/O), rejecting unrelated dirs holding recycled inodes.
    pub(super) fn once_folder(
        &self,
        parent: &Path,
        identity: &mut ItemIdentity,
        matches: fn(&ItemIdentity, &ItemIdentity) -> bool,
    ) -> bool {
        if !self.names_live(identity.parts()) {
            return false;
        }
        let resolved = self.symlinks.resolve_dir(parent);
        let (dir, name) = split_path(&resolved);
        self.once_resolved_parts(dir, name, identity, matches)
    }
}
