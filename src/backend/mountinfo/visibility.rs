use super::{MountTable, ParsedMount};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(super) struct VisibleMount {
    pub(super) index: usize,
    pub(super) parent: Option<usize>,
}

pub(super) struct Visibility {
    pub(super) mounts: Vec<VisibleMount>,
    at: HashMap<PathBuf, usize>,
}

impl Visibility {
    pub(super) fn enclosing(&self, path: &Path) -> Option<usize> {
        path.ancestors().find_map(|ancestor| self.at.get(ancestor).copied())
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
        let mut visibility = Self { mounts: Vec::new(), at: HashMap::new() };
        for &i in by_depth.iter().rev() {
            let path = entries[i].mount.as_path(body);
            if visibility.at.contains_key(path) {
                continue;
            }
            let parent = path.parent().and_then(|p| visibility.enclosing(p));
            let mut top = match parent {
                Some(parent) => {
                    let Some(&first) = attachments.get(&(path, entries[parent].id)) else {
                        continue;
                    };
                    first
                }
                None => root,
            };
            while let Some(&next) = attachments.get(&(path, entries[top].id)) {
                top = next;
            }
            visibility.at.insert(path.to_path_buf(), top);
            visibility.mounts.push(VisibleMount { index: top, parent });
        }
        Some(visibility)
    }
}

impl MountTable {
    pub(crate) fn scope_mounts(&self) -> impl DoubleEndedIterator<Item = (super::MountRef<'_>, Option<super::MountRef<'_>>)> {
        self.visibility.iter().flat_map(|v| &v.mounts).map(|m| {
            (self.mount_ref(m.index), m.parent.map(|p| self.mount_ref(p)))
        })
    }

    pub(crate) fn scope_enclosing(&self, path: &Path) -> Option<super::MountRef<'_>> {
        self.visibility.as_ref()?.enclosing(path).map(|i| self.mount_ref(i))
    }
}
