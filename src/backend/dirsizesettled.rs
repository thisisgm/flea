// The loop's settled sizes by folder path, so a re-list of an unchanged folder answers without a walk.
use super::{identity, Pins};
use crate::backend::dirsize::{CachedSize, Known};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Settled {
    pub(super) sizes: HashMap<PathBuf, (u64, Pins)>,
    keep: Vec<PathBuf>,
}

impl Settled {
    pub fn is_empty(&self) -> bool {
        self.sizes.is_empty()
    }

    // A size answers only while its pins are fresh and the path still names the folder it walked.
    pub fn get(&mut self, path: &Path) -> Option<u64> {
        self.get_matching(path, |root| identity(path) == Some(root))
    }

    // The initial row's stat already names the inode being sent to the client.
    pub fn get_listed(&mut self, path: &Path, identity: (u64, u64)) -> Option<u64> {
        self.get_matching(path, |root| root == identity)
    }

    fn get_matching(
        &mut self,
        path: &Path,
        matches: impl FnOnce((u64, u64)) -> bool,
    ) -> Option<u64> {
        let (bytes, pins) = self.sizes.get(path)?;
        if pins.fresh() && pins.root.is_some_and(matches) {
            return Some(*bytes);
        }
        self.sizes.remove(path);
        None
    }

    pub fn snapshot(
        &mut self,
        base: &Path,
        mut known: Known,
        outline_open: impl Fn(&Path) -> bool,
    ) -> Known {
        #[cfg(test)]
        super::SNAPSHOT_CALLS.set(super::SNAPSHOT_CALLS.get() + 1);
        self.sizes.retain(|path, (bytes, pins)| {
            if !known.contains_key(path)
                && !path.parent().is_some_and(|parent| {
                    parent == base || (parent.starts_with(base) && outline_open(parent))
                })
            {
                return true;
            }
            let fresh = pins.fresh() && pins.root.is_some_and(|root| identity(path) == Some(root));
            if fresh {
                known.insert(path.clone(), CachedSize::Watched(*bytes));
            } else {
                known.remove(path);
            }
            fresh
        });
        known
    }

    // Only a whole walk with every folder watched is kept; anything else gives its watches back here.
    pub fn settle(&mut self, path: PathBuf, bytes: u64, pins: Pins) -> bool {
        if !pins.fresh() {
            return false;
        }
        self.sizes.insert(path, (bytes, pins));
        true
    }

    // The folders the client's other tabs show, named by its list request.
    pub fn keep(&mut self, tabs: Vec<PathBuf>) {
        self.keep = tabs;
    }

    // A new listing keeps the folders it and the other tabs list. The rest leave here at once, and the caller drops their watches after it has answered.
    #[must_use = "dropping these pins removes their watches"]
    pub fn listed(&mut self, base: &Path, outline_open: impl Fn(&Path) -> bool) -> Vec<Pins> {
        let keep = &self.keep;
        self.sizes
            .extract_if(|path, (_, pins)| {
                !path.parent().is_some_and(|parent| {
                    parent == base
                        || (parent.starts_with(base) && outline_open(parent))
                        || keep.iter().any(|tab| tab == parent)
                }) || !pins.fresh()
            })
            .map(|(_, (_, pins))| pins)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.sizes.len()
    }
}
