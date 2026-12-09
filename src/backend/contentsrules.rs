use crate::backend::{iomount, scan::dot_hidden};
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(super) struct Directories<'a> {
    root: &'a Path,
    mounts: String,
    rules: HashMap<PathBuf, Option<HashSet<Vec<u8>>>>,
}

impl<'a> Directories<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            mounts: std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default(),
            rules: HashMap::new(),
        }
    }

    // Probe only directories that can affect a match, and cache absent rules too.
    pub(super) fn is_hidden(&mut self, relative: &Path) -> bool {
        let (Some(parent), Some(name)) = (relative.parent(), relative.file_name()) else {
            return false;
        };
        let names = match self.rules.get(parent) {
            Some(names) => names,
            None => self.rules.entry(parent.to_path_buf()).or_insert_with(|| {
                let folder = self.root.join(parent);
                let owned = folder.clone();
                iomount::call(&folder, &self.mounts, "searchcontents", move || {
                    dot_hidden::read(&owned)
                })
                .ok()
                .flatten()
            }),
        };
        names
            .as_ref()
            .is_some_and(|names| names.contains(name.as_bytes()))
    }
}
