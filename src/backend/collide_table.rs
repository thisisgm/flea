// The mount table a collision question reads once, and the hop each name takes from it.
use crate::backend::{
    iomount::{self, MountSnapshot},
    undo::ItemIdentity,
};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// One question's read of the mount table: a name that is itself a remote mountpoint takes the guarded hop its local folder alone would not.
pub(crate) struct Table {
    snap: Arc<MountSnapshot>,
    dest_remote: bool,
    points: HashMap<PathBuf, bool>,
}

impl Table {
    pub(crate) fn read(dest: &Path) -> Table {
        Self::read_with_real(dest, None)
    }

    pub(crate) fn read_with_real(dest: &Path, real: Option<&Path>) -> Table {
        #[cfg(test)]
        crate::backend::opsprobe::table_read(dest);
        let snap = iomount::mount_snapshot().unwrap_or_else(|_| MountSnapshot::from_body(String::new()));
        Self::from_path(snap, dest, real.is_some_and(|path| path.as_os_str() == dest.as_os_str()))
    }

    #[cfg(test)]
    pub(crate) fn of(body: String, dest: &Path) -> Table {
        Table::from_snapshot(MountSnapshot::from_body(body), dest)
    }

    pub(crate) fn from_snapshot(snap: Arc<MountSnapshot>, dest: &Path) -> Table {
        Self::from_path(snap, dest, false)
    }

    fn from_path(snap: Arc<MountSnapshot>, dest: &Path, canonical: bool) -> Table {
        let dest_remote = if canonical { snap.table.classify_resolved(dest).1 } else { snap.table.is_remote(dest) };
        Table {
            dest_remote,
            points: crate::backend::mountinfo::wedge_points_in(&snap.body),
            snap,
        }
    }

    // The mount table one question works from, with dest resolved; None when dest's server is not answering.
    pub(crate) fn for_question(
        snap: Option<Arc<MountSnapshot>>,
        dest: &Path,
    ) -> (Table, Option<PathBuf>) {
        let table = match snap {
            Some(snap) => {
                #[cfg(test)]
                crate::backend::opsprobe::table_read(dest);
                Table::from_snapshot(snap, dest)
            }
            None => Table::read(dest),
        };
        let real = match table.canonicalize(dest) {
            Ok(real) => Some(real),
            Err(_) if table.dest_remote && table.is_stuck(dest) => None,
            Err(_) => Some(dest.to_path_buf()),
        };
        (table, real)
    }

    pub(crate) fn snapshot(&self) -> Arc<MountSnapshot> {
        Arc::clone(&self.snap)
    }

    pub(crate) fn body(&self) -> &str {
        &self.snap.body
    }

    pub(crate) fn dest_remote(&self) -> bool {
        self.dest_remote
    }

    pub(crate) fn for_dir(&self, dir: &Path) -> bool {
        self.snap.table.is_remote(dir)
    }

    pub(crate) fn is_mountpoint(&self, dst: &Path) -> bool {
        !self.points.is_empty()
            && self
                .points
                .contains_key(&*crate::backend::opsreq::destdir::spelled(dst))
    }

    pub(crate) fn same_mount(&self, a: &Path, b: &Path) -> bool {
        self.snap.table.mount_key(a) == self.snap.table.mount_key(b)
    }

    pub(crate) fn is_stuck(&self, path: &Path) -> bool {
        let (mount, remote) = self.snap.table.classify_io(path);
        remote && iomount::is_stuck(&mount, iomount::STUCK_TTL)
    }

    // A name one component under a folder sits on that folder's mount unless it is a mountpoint itself.
    pub(super) fn remote_under(&self, dst: &Path, dir_remote: bool) -> bool {
        if self.points.is_empty() {
            return dir_remote;
        }
        self.points
            .get(&*crate::backend::opsreq::destdir::spelled(dst))
            .copied()
            .unwrap_or(dir_remote)
    }

    // A name one component under dest sits on dest's mount unless it is a mountpoint itself, so the table is asked about that name alone.
    pub(super) fn remote(&self, dst: &Path) -> bool {
        self.remote_under(dst, self.dest_remote)
    }

    pub(crate) fn symlink_metadata_under(
        &self,
        path: &Path,
        dir_remote: bool,
    ) -> Result<std::fs::Metadata, FleaError> {
        if !self.remote_under(path, dir_remote) {
            return path
                .symlink_metadata()
                .map_err(|e| crate::error::from_io("journal", &path.exact_text(), &e));
        }
        let owned = path.to_path_buf();
        iomount::call_nofollow_in(path, &self.snap.table, "journal", move || {
            owned
                .symlink_metadata()
                .map_err(|e| crate::error::from_io("journal", &owned.exact_text(), &e))
        })
        .unwrap_or_else(Err)
    }

    pub(crate) fn canonicalize(&self, path: &Path) -> Result<PathBuf, FleaError> {
        if !self.snap.table.is_remote(path) {
            return path
                .canonicalize()
                .map_err(|e| crate::error::from_io("journal", &path.exact_text(), &e));
        }
        let owned = path.to_path_buf();
        iomount::call_in(path, &self.snap.table, "journal", move || {
            owned
                .canonicalize()
                .map_err(|e| crate::error::from_io("journal", &owned.exact_text(), &e))
        })
        .unwrap_or_else(Err)
    }

    pub(crate) fn dir_len(&self, dir: &Path) -> Option<u64> {
        let owned = dir.to_path_buf();
        iomount::call_in(dir, &self.snap.table, "journal", move || {
            owned.metadata().map(|m| m.len()).ok()
        })
        .ok()
        .flatten()
    }
}

// A name on a local mount is looked at inline, as iomount::call does; only a remote one pays its guarded hop for every name.
pub(crate) fn identity_in(dst: &Path, table: &Table) -> Result<ItemIdentity, crate::error::FleaError> {
    identity_under(dst, table, table.dest_remote)
}

// Same as identity_in for a file one component under a nested folder whose own remoteness was read once.
pub(crate) fn identity_under(
    dst: &Path,
    table: &Table,
    dir_remote: bool,
) -> Result<ItemIdentity, crate::error::FleaError> {
    #[cfg(test)]
    super::remote_tests::note_target_ask(dst);
    table
        .symlink_metadata_under(dst, dir_remote)
        .map(|meta| ItemIdentity::record(&meta))
}

// Same-folder check with remote-guarded parent canonicalization.
pub(crate) fn already_there_guarded(
    src: &Path,
    name: &str,
    dst: &Path,
    dest_real: &Path,
    parents: &mut Parents,
    table: &Table,
) -> bool {
    let src_here = src.parent().map_or_else(
        || src.to_path_buf(),
        |p| parents.resolve_in(p, table).join(flea::bytename::view(name)),
    );
    dst == src || dest_real.join(flea::bytename::view(name)) == src_here
}

// The folders one question has resolved: a selection shares a few, and a canonicalize is a readlink per component.
#[derive(Default)]
pub(crate) struct Parents {
    real: HashMap<PathBuf, PathBuf>,
    remote: HashMap<PathBuf, bool>,
}

impl Parents {
    pub(crate) fn resolve(&mut self, parent: &Path) -> &Path {
        if !self.real.contains_key(parent) {
            #[cfg(test)]
            crate::backend::opsprobe::resolve(parent);
            self.real.insert(parent.to_path_buf(), parent.canonicalize().unwrap_or_else(|_| parent.to_path_buf()));
        }
        &self.real[parent]
    }

    pub(crate) fn is_remote(&mut self, parent: &Path, table: &Table) -> bool {
        *self
            .remote
            .entry(parent.to_path_buf())
            .or_insert_with(|| table.for_dir(parent))
    }

    pub(crate) fn resolve_in(&mut self, parent: &Path, table: &Table) -> &Path {
        if !self.real.contains_key(parent) {
            #[cfg(test)]
            crate::backend::opsprobe::resolve(parent);
            let resolved = if self.is_remote(parent, table) {
                table.canonicalize(parent).ok()
            } else {
                parent.canonicalize().ok()
            };
            self.real
                .insert(parent.to_path_buf(), resolved.unwrap_or_else(|| parent.to_path_buf()));
        }
        &self.real[parent]
    }

    // What canonicalize gives a source that is not itself a symlink: its folder resolved once for the batch, then its own name.
    pub(crate) fn real_of(&mut self, src: &Path) -> PathBuf {
        match (src.parent(), src.file_name()) {
            (Some(parent), Some(name)) => self.resolve(parent).join(name),
            _ => src.canonicalize().unwrap_or_else(|_| src.to_path_buf()),
        }
    }
}
