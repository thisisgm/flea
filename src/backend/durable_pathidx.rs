// Sorted component-ordered path indexes for O(log D) pending-descendant queries in PinnedDirs.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Included, Unbounded};
use std::path::{Path, PathBuf};

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static PATH_COMPARISONS: Cell<usize> = const { Cell::new(0) };
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_reset_path_comparisons() {
    PATH_COMPARISONS.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn test_take_path_comparisons() -> usize {
    PATH_COMPARISONS.with(|c| c.replace(0))
}

#[cfg(test)]
pub(super) fn count_comparisons<T>(f: impl FnOnce() -> T) -> T {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            COUNTING.with(|c| c.set(self.0));
        }
    }
    let prev = COUNTING.with(|c| c.replace(true));
    let _g = Guard(prev);
    f()
}

#[cfg(not(test))]
pub(super) fn count_comparisons<T>(f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct PathKey(PathBuf);

#[cfg(test)]
impl PathKey {
    fn from_path(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
    fn as_path(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
impl PartialEq for PathKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

#[cfg(test)]
impl Eq for PathKey {}

#[cfg(test)]
impl PartialOrd for PathKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
impl Ord for PathKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if COUNTING.with(|c| c.get()) {
            PATH_COMPARISONS.with(|c| c.set(c.get() + 1));
        }
        self.0.cmp(&other.0)
    }
}

#[cfg(not(test))]
type Stored = PathBuf;
#[cfg(test)]
type Stored = PathKey;

fn into_stored(path: &Path) -> Stored {
    #[cfg(not(test))]
    {
        path.to_path_buf()
    }
    #[cfg(test)]
    {
        PathKey::from_path(path)
    }
}

fn stored_path(key: &Stored) -> &Path {
    key.as_path()
}

#[derive(Default)]
pub(in super::super) struct PathSet(BTreeSet<Stored>);

impl PathSet {
    pub(in super::super) fn insert(&mut self, path: &Path) {
        self.0.insert(into_stored(path));
    }

    pub(in super::super) fn remove(&mut self, path: &Path) {
        #[cfg(not(test))]
        {
            self.0.remove(path);
        }
        #[cfg(test)]
        {
            self.0.remove(&PathKey::from_path(path));
        }
    }

    pub(in super::super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(in super::super) fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.0.retain(|k| keep(stored_path(k)));
    }

    pub(in super::super) fn iter(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().map(stored_path)
    }

    // Rust Path::cmp compares components() lexicographically, identical to Path::starts_with(),
    // so any entry with prefix `dir` lies in `[dir, ..)` starting at its minimum element.
    pub(super) fn has_prefix(&self, dir: &Path) -> bool {
        #[cfg(not(test))]
        {
            self.0
                .range::<Path, _>((Included(dir), Unbounded))
                .next()
                .is_some_and(|next| next.starts_with(dir))
        }
        #[cfg(test)]
        {
            let key = PathKey::from_path(dir);
            self.0.range((Included(key), Unbounded)).next().is_some_and(|next| {
                if COUNTING.with(|c| c.get()) {
                    PATH_COMPARISONS.with(|c| c.set(c.get() + 1));
                }
                next.as_path().starts_with(dir)
            })
        }
    }
}

#[derive(Default)]
pub(super) struct PathBag(BTreeMap<Stored, usize>);

impl PathBag {
    pub(super) fn inc(&mut self, path: &Path) {
        #[cfg(not(test))]
        {
            if let Some(count) = self.0.get_mut(path) {
                *count += 1;
            } else {
                self.0.insert(path.to_path_buf(), 1);
            }
        }
        #[cfg(test)]
        {
            *self.0.entry(PathKey::from_path(path)).or_insert(0) += 1;
        }
    }

    pub(super) fn dec(&mut self, path: &Path) {
        #[cfg(not(test))]
        {
            let remove = match self.0.get_mut(path) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => true,
                None => false,
            };
            if remove {
                self.0.remove(path);
            }
        }
        #[cfg(test)]
        {
            let key = PathKey::from_path(path);
            let remove = match self.0.get_mut(&key) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => true,
                None => false,
            };
            if remove {
                self.0.remove(&key);
            }
        }
    }

    pub(super) fn has_prefix(&self, dir: &Path) -> bool {
        #[cfg(not(test))]
        {
            self.0
                .range::<Path, _>((Included(dir), Unbounded))
                .next()
                .is_some_and(|(next, _)| next.starts_with(dir))
        }
        #[cfg(test)]
        {
            let key = PathKey::from_path(dir);
            self.0.range((Included(key), Unbounded)).next().is_some_and(|(next, _)| {
                if COUNTING.with(|c| c.get()) {
                    PATH_COMPARISONS.with(|c| c.set(c.get() + 1));
                }
                next.as_path().starts_with(dir)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_index_handles_siblings_normalization_and_refcounts() {
        let mut set = PathSet::default();
        for p in ["/x/a-2", "/x/a0", "/x/a_", "/x/b"] {
            set.insert(Path::new(p));
        }
        assert!(!set.has_prefix(Path::new("/x/a")));
        assert!(!set.has_prefix(Path::new("/x/a/")));
        assert!(!set.has_prefix(Path::new("/x/./a")));

        set.insert(Path::new("/x/a/b"));
        assert!(set.has_prefix(Path::new("/x/a")));
        assert!(set.has_prefix(Path::new("/x/a/")));
        assert!(set.has_prefix(Path::new("/x/./a")));
        assert!(set.has_prefix(Path::new("/x/a/b")));
        assert!(!set.has_prefix(Path::new("/x/a/c")));

        let mut bag = PathBag::default();
        bag.inc(Path::new("/x/a/b"));
        bag.inc(Path::new("/x/./a/b/"));
        bag.inc(Path::new("/x/a-2"));
        assert!(bag.has_prefix(Path::new("/x/a")));
        bag.dec(Path::new("/x/a/b"));
        assert!(bag.has_prefix(Path::new("/x/a")), "second ref keeps /x/a/b indexed");
        bag.dec(Path::new("/x/a/b"));
        assert!(!bag.has_prefix(Path::new("/x/a")), "sibling /x/a-2 must not match /x/a");
    }
}
