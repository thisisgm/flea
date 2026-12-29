use crate::backend::{iomount, mountinfo::MountTable, scan::dot_hidden};
use foldhash::quality::RandomState;
use std::collections::{HashMap, VecDeque};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

// Bound cached .hidden sets and map/set metadata overhead per contents search.
const CACHE_BYTES_LIMIT: usize = 8 * 1024 * 1024;
const ENTRY_OVERHEAD: usize = 64;

struct RuleEntry {
    names: Option<dot_hidden::Names>,
    bytes: usize,
}

pub(super) struct Directories<'a> {
    root: &'a Path,
    mounts: Arc<MountTable>,
    rules: HashMap<Rc<Path>, RuleEntry, RandomState>,
    order: VecDeque<Rc<Path>>,
    cached_bytes: usize,
    limit: usize,
}

impl<'a> Directories<'a> {
    pub(super) fn with_mounts(root: &'a Path, mounts: Arc<MountTable>) -> Self {
        Self {
            root,
            mounts,
            rules: HashMap::default(),
            order: VecDeque::new(),
            cached_bytes: 0,
            limit: CACHE_BYTES_LIMIT,
        }
    }

    #[cfg(test)]
    fn with_limit(root: &'a Path, limit: usize) -> Self {
        Self {
            root,
            mounts: iomount::mount_table().unwrap_or_else(|_| MountTable::empty()),
            rules: HashMap::default(),
            order: VecDeque::new(),
            cached_bytes: 0,
            limit,
        }
    }

    // Probe only directories that can affect a match, and cache absent rules too.
    pub(super) fn is_hidden(&mut self, relative: &Path) -> bool {
        let (Some(parent), Some(name)) = (relative.parent(), relative.file_name()) else {
            return false;
        };
        let name = name.as_bytes();
        let contains = |names: &Option<dot_hidden::Names>| {
            names.as_ref().is_some_and(|names| names.contains(name))
        };
        if let Some(entry) = self.rules.get(parent) {
            return contains(&entry.names);
        }

        let folder = self.root.join(parent);
        let owned = folder.clone();
        let names = iomount::call_in(&folder, &self.mounts, "searchcontents", move || {
            dot_hidden::read(&owned)
        })
        .ok()
        .flatten();
        let hidden = contains(&names);
        self.cache(parent, names);
        hidden
    }

    fn cache(&mut self, parent: &Path, names: Option<dot_hidden::Names>) {
        let names_bytes: usize = names
            .iter()
            .flatten()
            .map(|name| name.len() + ENTRY_OVERHEAD)
            .sum();
        let bytes = ENTRY_OVERHEAD + parent.as_os_str().len() + names_bytes;
        if bytes > self.limit {
            return;
        }
        while self.cached_bytes > self.limit - bytes {
            let oldest = self.order.pop_front().expect("cached directory");
            let removed = self.rules.remove(&oldest).expect("queued directory");
            self.cached_bytes -= removed.bytes;
        }
        let parent = Rc::from(parent);
        self.order.push_back(Rc::clone(&parent));
        self.rules.insert(parent, RuleEntry { names, bytes });
        self.cached_bytes += bytes;
    }
}

// The identity of the folder searched, or why it cannot be one.
pub(crate) fn root_identity(root: &Path, mounts: &MountTable) -> Result<(u64, u64), String> {
    let owned = root.to_path_buf();
    let meta = iomount::call_in(root, mounts, "searchcontents", move || owned.metadata())
        .map_err(|error| error.msg)?
        .map_err(|error| error.to_string())?;
    meta.is_dir()
        .then(|| (meta.dev(), meta.ino()))
        .ok_or_else(|| "not a directory".into())
}

pub(crate) fn root_writable(root: &Path, mounts: &MountTable) -> Result<bool, String> {
    let owned = root.to_path_buf();
    iomount::call_in(root, mounts, "searchcontents", move || {
        crate::backend::ops::dir_writable(&owned)
    })
    .map_err(|error| error.msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::path::PathBuf;

    #[test]
    fn contents_rules_bound_both_present_and_absent_entries() {
        const DIRECTORIES: usize = 32;
        let dir = TestDir::new("contents-rules-limit");
        let limit = ENTRY_OVERHEAD * 4;
        for present in [true, false] {
            let mut rules = Directories::with_limit(dir.path(), limit);
            for i in 0..DIRECTORIES {
                let folder = format!("{present}-{i}");
                dir.dir(&folder);
                if present {
                    dir.file(&format!("{folder}/.hidden"), "quiet.txt\n");
                }
                let relative = PathBuf::from(folder).join("quiet.txt");
                for _ in 0..2 {
                    assert_eq!(rules.is_hidden(&relative), present);
                    assert!(rules.cached_bytes <= limit);
                }
            }
            assert!(rules.cached_bytes > 0);
            assert!(rules.rules.len() < DIRECTORIES);
        }
    }

    #[test]
    fn contents_rules_reread_an_evicted_directory() {
        let dir = TestDir::new("contents-rules-eviction");
        for folder in ["first", "second"] {
            dir.dir(folder);
            dir.file(&format!("{folder}/.hidden"), "quiet.txt\n");
        }
        let mut rules = Directories::with_limit(dir.path(), ENTRY_OVERHEAD * 3);
        let first = Path::new("first/quiet.txt");
        assert!(rules.is_hidden(first));
        assert!(rules.is_hidden(Path::new("second/quiet.txt")));
        assert!(!rules.rules.contains_key(Path::new("first")));
        assert!(rules.is_hidden(first));
        assert!(rules.rules.contains_key(Path::new("first")));
    }

    #[test]
    fn contents_rules_answer_without_caching_an_oversize_set() {
        let dir = TestDir::new("contents-rules-oversize");
        dir.file(".hidden", "quiet.txt\nanother.txt\n");
        let mut rules = Directories::with_limit(dir.path(), ENTRY_OVERHEAD * 2);

        assert!(rules.is_hidden(Path::new("quiet.txt")));
        assert!(!rules.is_hidden(Path::new("visible.txt")));
        assert_eq!(rules.cached_bytes, 0);
        assert!(rules.rules.is_empty());
        assert!(rules.order.is_empty());
    }
}
