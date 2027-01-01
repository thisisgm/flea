// Path-ownership mutation, expiration, copy, and move operations for Recreated.
use super::{split_path, DirEntries, Recreated};
use crate::backend::link::LinkKind;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;

impl Recreated {
    fn expire_active_only(&mut self, resolved_dir: &Path, name: &OsStr) {
        if self.active.is_empty() {
            return;
        }
        let remove_dir = if let Some(entries) = self.active.get_mut(resolved_dir) {
            if let Some(slots) = entries.remove(name) {
                Self::drop_slots(&self.pairs, &mut self.active_items, slots);
            }
            entries.is_empty()
        } else {
            false
        };
        if remove_dir {
            self.active.remove(resolved_dir);
            self.dec_ancestors(resolved_dir);
        }
    }

    pub(in super::super) fn expire_in_dir_resolved(&mut self, resolved_dir: &Path, name: &OsStr) {
        self.expire_active_only(resolved_dir, name);
        self.symlinks.clear_link_parts(resolved_dir, name);
    }

    pub(in super::super) fn expire_path(&mut self, path: &Path) {
        if self.active.is_empty() && !self.symlinks.has_links() {
            return;
        }
        let resolved = self.symlinks.resolve_parent_only(path).into_owned();
        let (dir, name) = split_path(&resolved);
        self.expire_in_dir_resolved(dir, name);
    }

    pub(in super::super) fn copy_path(&mut self, from: &Path, to: &Path) {
        if self.active.is_empty() && !self.symlinks.has_links() {
            return;
        }
        let resolved_to = self.symlinks.resolve_parent_only(to).into_owned();
        let (dir, name) = split_path(&resolved_to);
        self.expire_active_only(dir, name);
        if self.symlinks.has_links() {
            let resolved_from = self.symlinks.resolve_parent_only(from).into_owned();
            self.symlinks.copy_path(&resolved_from, &resolved_to);
        }
    }

    pub(in super::super) fn copy_link_in_list(
        &mut self,
        resolved_base: &Path,
        from: &[u8],
        resolved_dest: &Path,
        name: &OsStr,
    ) {
        self.expire_active_only(resolved_dest, name);
        if !self.symlinks.has_links() {
            return;
        }
        if from.is_empty() {
            self.symlinks
                .copy_link_parts(resolved_base, name, resolved_dest, name);
        } else {
            let (dir, leaf) = split_path(Path::new(OsStr::from_bytes(from)));
            let resolved_src_dir = self.symlinks.resolve_dir(dir).into_owned();
            self.symlinks
                .copy_link_parts(&resolved_src_dir, leaf, resolved_dest, name);
        }
    }

    pub(in super::super) fn record_link(&mut self, path: &Path, source: &Path, kind: &LinkKind) {
        if self.active.is_empty() {
            return;
        }
        let resolved = self.symlinks.resolve_parent_only(path).into_owned();
        let (dir, name) = split_path(&resolved);
        self.expire_in_dir_resolved(dir, name);
        self.symlinks.record_link(&resolved, source, kind);
    }

    pub(in super::super) fn expire_subtree(&mut self, path: &Path) {
        if self.active.is_empty() && !self.symlinks.has_links() {
            return;
        }
        let resolved = self.symlinks.resolve_parent_only(path).into_owned();
        let (dir, name) = split_path(&resolved);
        self.expire_in_dir_resolved(dir, name);
        if self.ancestors.contains_key(&resolved) {
            let doomed: Vec<Arc<Path>> = self
                .active
                .keys()
                .filter(|d| d.strip_prefix(&resolved).is_ok())
                .cloned()
                .collect();
            for d in doomed {
                if let Some(entries) = self.active.remove(&d) {
                    self.dec_ancestors(&d);
                    for (_, slots) in entries {
                        Self::drop_slots(&self.pairs, &mut self.active_items, slots);
                    }
                }
            }
        }
        self.symlinks.expire_subtree(&resolved);
    }

    // Transfers exact and component-boundary descendant ownership and symlinks from `from` to `to` in at most one table scan.
    pub(in super::super) fn move_path(&mut self, from: &Path, to: &Path) {
        if self.active.is_empty() && !self.symlinks.has_links() {
            return;
        }
        let from = self.symlinks.resolve_parent_only(from).into_owned();
        let to = self.symlinks.resolve_parent_only(to).into_owned();
        if to.strip_prefix(&from).is_ok() {
            return;
        }
        if !self.active.is_empty() {
            let (from_dir, from_name) = split_path(&from);
            let mut exact = None;
            let remove_from_dir = self.active.get_mut(from_dir).is_some_and(|e| {
                exact = e.remove(from_name);
                e.is_empty()
            });
            if remove_from_dir {
                self.active.remove(from_dir);
                self.dec_ancestors(from_dir);
            }
            let (has_from, has_to) = (
                self.ancestors.contains_key(&from),
                self.ancestors.contains_key(&to),
            );
            let (mut from_keys, mut to_keys) = (Vec::new(), Vec::new());
            if has_from || has_to {
                for d in self.active.keys() {
                    if has_from && d.strip_prefix(&from).is_ok() {
                        from_keys.push(Arc::clone(d));
                    } else if has_to && d.strip_prefix(&to).is_ok() {
                        to_keys.push(Arc::clone(d));
                    }
                }
            }
            let moved_dirs: Vec<(Arc<Path>, DirEntries)> = from_keys
                .into_iter()
                .filter_map(|d| {
                    let rel = d.strip_prefix(&from).ok()?;
                    let next: Arc<Path> = if rel.as_os_str().is_empty() {
                        Arc::from(to.as_path())
                    } else {
                        Arc::from(to.join(rel))
                    };
                    let entries = self.active.remove(&d)?;
                    self.dec_ancestors(&d);
                    Some((next, entries))
                })
                .collect();
            let (to_dir, to_name) = split_path(&to);
            self.expire_in_dir_resolved(to_dir, to_name);
            for d in to_keys {
                if let Some(entries) = self.active.remove(&d) {
                    self.dec_ancestors(&d);
                    for (_, slots) in entries {
                        Self::drop_slots(&self.pairs, &mut self.active_items, slots);
                    }
                }
            }
            if let Some(slots) = exact {
                let dir_arc = match self.active.get_key_value(to_dir) {
                    Some((k, _)) => Arc::clone(k),
                    None => {
                        self.inc_ancestors(to_dir);
                        Arc::from(to_dir)
                    }
                };
                self.active
                    .entry(dir_arc)
                    .or_default()
                    .insert(Arc::from(to_name), slots);
            }
            for (next_dir, entries) in moved_dirs {
                if !self.active.contains_key(next_dir.as_ref()) {
                    self.inc_ancestors(&next_dir);
                }
                self.active.insert(next_dir, entries);
            }
        }
        self.symlinks.move_path(&from, &to);
    }
}
