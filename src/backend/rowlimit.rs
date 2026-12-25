//! Per-mount concurrency cap for remote sort and window readers.
use std::collections::HashMap;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

// A stalled share holds at most this many live row-reader threads; local folders and other mounts keep moving.
pub(crate) const READERS_PER_MOUNT: usize = 2;

#[derive(Default)]
pub(crate) struct RowLimit {
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
}

// Held by the thread doing the actual filesystem calls until that read exits or unwinds.
pub struct RowPermit {
    active: Arc<Mutex<HashMap<PathBuf, usize>>>,
    mount: PathBuf,
}

impl RowLimit {
    pub(crate) fn try_acquire(&self, mount: PathBuf) -> Option<RowPermit> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let count = active.get(&mount).copied().unwrap_or(0);
        if count >= READERS_PER_MOUNT {
            return None;
        }
        *active.entry(mount.clone()).or_insert(0) += 1;
        Some(RowPermit {
            active: Arc::clone(&self.active),
            mount,
        })
    }

    #[cfg(test)]
    pub(crate) fn active(&self, mount: &Path) -> usize {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(mount)
            .copied()
            .unwrap_or(0)
    }
}

impl Drop for RowPermit {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = active.get_mut(&self.mount) {
            *count -= 1;
            if *count == 0 {
                active.remove(&self.mount);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_enforce_per_mount_limit_and_free_on_drop() {
        let limit = RowLimit::default();
        let mount_a = PathBuf::from("/mnt/a");
        let mount_b = PathBuf::from("/mnt/b");
        let mut held = Vec::new();
        for _ in 0..READERS_PER_MOUNT {
            held.push(limit.try_acquire(mount_a.clone()).expect("slot available"));
        }
        assert_eq!(limit.active(&mount_a), READERS_PER_MOUNT);
        assert!(limit.try_acquire(mount_a.clone()).is_none(), "mount A at cap");
        let permit_b = limit
            .try_acquire(mount_b.clone())
            .expect("mount B stays independent");
        assert_eq!(limit.active(&mount_b), 1);
        held.pop();
        assert_eq!(limit.active(&mount_a), READERS_PER_MOUNT - 1);
        let reacquired = limit
            .try_acquire(mount_a.clone())
            .expect("freed slot on mount A");
        drop(reacquired);
        drop(held);
        drop(permit_b);
        assert_eq!(limit.active(&mount_a), 0);
        assert_eq!(limit.active(&mount_b), 0);
    }
}
