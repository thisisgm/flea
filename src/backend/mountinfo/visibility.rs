use super::{MountTable, ParsedMount};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(super) struct VisibleMount {
    pub(super) index: usize,
    pub(super) parent: Option<usize>,
}

pub(super) struct Visibility {
    pub(super) mounts: Vec<VisibleMount>,
    at: HashMap<PathBuf, usize>,
    folded: HashMap<usize, HashMap<PathBuf, usize>>,
    root: usize,
}

impl Visibility {
    fn exact(&self, path: &Path) -> Option<usize> {
        path.ancestors().find_map(|ancestor| self.at.get(ancestor).copied())
    }

    fn enclosing(&self, table: &MountTable, path: &Path) -> Option<usize> {
        if self.folded.is_empty() || !path.is_absolute() {
            let found = self.exact(path);
            #[cfg(test)]
            if found.is_some() {
                super::visit_row();
            }
            return found;
        }
        let mut mount = self.root;
        let mut key = PathBuf::new();
        if !self.folded.contains_key(&mount) {
            key.push("/");
        }
        // Each mount changes the name matching rules for the next attachment.
        for name in path.iter().skip(1) {
            let next = if let Some(children) = self.folded.get(&mount) {
                push_folded(&mut key, name);
                children.get(&key)
            } else {
                key.push(name);
                self.at.get(&key)
            };
            if let Some(&next) = next {
                #[cfg(test)]
                super::visit_row();
                mount = next;
                key.clear();
                if !self.folded.contains_key(&mount) {
                    key.push(table.mount_ref(mount).mount());
                }
            }
        }
        Some(mount)
    }

    pub(super) fn read(body: &str, entries: &[ParsedMount], by_depth: &[usize]) -> Option<Self> {
        let mut ids = HashMap::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            if entry.id == 0 || ids.insert(entry.id, i).is_some() {
                return None;
            }
        }
        let mut root = None;
        let mut attachments = HashMap::with_capacity(entries.len());
        for (i, entry) in entries.iter().enumerate() {
            let path = entry.mount.as_path(body);
            // A namespace root can name itself or a parent outside the snapshot.
            if path == Path::new("/") && entry.id == entry.parent_id {
                if root.replace(i).is_some() {
                    return None;
                }
            } else if let Some(&parent) = ids.get(&entry.parent_id) {
                if !path.starts_with(entries[parent].mount.as_path(body))
                    || attachments.insert((path, entry.parent_id), i).is_some()
                {
                    return None;
                }
            } else if path != Path::new("/") || root.replace(i).is_some() {
                return None;
            }
        }
        // Every row must reach the namespace root, including hidden members of same-point stacks.
        let root = root?;
        let mut seen = vec![false; entries.len()];
        seen[root] = true;
        let mut pending = Vec::new();
        for mut i in 0..entries.len() {
            while !seen[i] {
                seen[i] = true;
                pending.push(i);
                i = *ids.get(&entries[i].parent_id)?;
            }
            if pending.contains(&i) {
                return None;
            }
            pending.clear();
        }
        let mut visibility = Self {
            mounts: Vec::new(),
            at: HashMap::new(),
            folded: HashMap::new(),
            root,
        };
        for &i in by_depth.iter().rev() {
            let path = entries[i].mount.as_path(body);
            if visibility.at.contains_key(path) {
                continue;
            }
            let parent = path.parent().and_then(|p| visibility.exact(p));
            let mut top = root;
            // Absolute lookup starts on the process root, beneath any stack at "/".
            if let Some(parent) = parent {
                let Some(&first) = attachments.get(&(path, entries[parent].id)) else {
                    continue;
                };
                top = first;
                while let Some(&next) = attachments.get(&(path, entries[top].id)) {
                    top = next;
                }
                let parent_path = entries[parent].mount.as_path(body);
                let parent_kind = entries[parent].fstype.get(body);
                if folds_boundaries(parent_kind) {
                    let mut key = PathBuf::new();
                    for name in path.strip_prefix(parent_path).ok()?.iter() {
                        push_folded(&mut key, name);
                    }
                    if visibility.folded.entry(parent).or_default().insert(key, top).is_some() {
                        return None;
                    }
                }
            }
            visibility.at.insert(path.to_path_buf(), top);
            visibility.mounts.push(VisibleMount { index: top, parent });
        }
        Some(visibility)
    }
}

fn folds_boundaries(fstype: &str) -> bool {
    matches!(fstype, "vfat" | "msdos" | "exfat" | "ntfs" | "ntfs3" | "hfsplus" | "hfs")
}

fn push_folded(path: &mut PathBuf, name: &OsStr) {
    if let Some(name) = name.to_str() {
        path.push(name.to_lowercase());
    } else {
        path.push(name);
    }
}

impl MountTable {
    pub(crate) fn scope_mounts(&self) -> impl DoubleEndedIterator<Item = (super::MountRef<'_>, Option<super::MountRef<'_>>)> {
        self.visibility.iter().flat_map(|v| &v.mounts).map(|m| {
            #[cfg(test)]
            super::visit_row();
            (self.mount_ref(m.index), m.parent.map(|p| self.mount_ref(p)))
        })
    }

    pub(crate) fn scope_enclosing(&self, path: &Path) -> Option<super::MountRef<'_>> {
        self.visibility.as_ref()?.enclosing(self, path).map(|i| self.mount_ref(i))
    }
}
