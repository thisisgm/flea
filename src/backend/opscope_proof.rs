// A path behind a server can pass a link that leads back to a local disk, which only a worker may look for.
use super::parent::RemoteParent;
use super::roots::work_roots;
use super::walk::{walk_path, Walk};
use crate::backend::archivework::{workhome::WorkSlot, WORK_PREFIX};
use crate::backend::iomount::mount_table;
use crate::backend::jobwork::Work;
use crate::backend::mountinfo::{MountRef, MountTable};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

// The server folders of one operation found to pass no link, each with the mount it was read on.
#[derive(Clone, Default)]
pub(crate) struct Proof {
    direct: Arc<Mutex<HashMap<PathBuf, u32>>>,
    #[cfg(test)]
    fixture: bool,
}

impl Proof {
    pub(crate) fn of(work: &Work, work_dir: &WorkSlot) -> Self {
        let (proof, work, work_dir) = (Self::default(), work.clone(), Arc::clone(work_dir));
        proof.start(move |table| {
            work_roots(&work, table, &work_dir).map(|scope| scope.folders()).unwrap_or_default()
        });
        proof
    }

    // A server that does not answer holds only this thread, and its folders stay unproven.
    pub(super) fn start(&self, folders: impl FnOnce(&MountTable) -> HashSet<PathBuf> + Send + 'static) {
        let Ok(table) = mount_table() else { return };
        let direct = Arc::clone(&self.direct);
        std::thread::spawn(move || {
            for folder in folders(&table) {
                let Ok(Walk::Remote { mut hops, .. }) = walk_path(&folder, &table) else { continue };
                if let Some(path) = hops.pop()
                    && let Some(mount) = table.scope_enclosing(&path)
                    && RemoteParent::checked(&path, &table).is_ok_and(|parent| parent.is_direct())
                {
                    direct.lock().unwrap_or_else(PoisonError::into_inner).insert(path, mount.scope_id());
                }
            }
        });
    }

    pub(super) fn holds(&self, path: &Path, mount: MountRef<'_>) -> bool {
        // An archive job makes its own work folder, so only the folder around it could be a link.
        let stage = path.file_name().is_some_and(|name| name.as_encoded_bytes().starts_with(WORK_PREFIX.as_bytes()));
        let path = path.parent().filter(|_| stage).unwrap_or(path);
        #[cfg(test)]
        if self.fixture {
            return !path.ancestors().take_while(|at| *at != mount.mount()).any(Path::is_symlink);
        }
        mount.scope_at_root(path)
            || self.direct.lock().unwrap_or_else(PoisonError::into_inner).get(path) == Some(&mount.scope_id())
    }

    // Stands for a finished proof under a mount table that exists only in the test.
    #[cfg(test)]
    pub(super) fn fixture() -> Self {
        Self { fixture: true, ..Self::default() }
    }
}
