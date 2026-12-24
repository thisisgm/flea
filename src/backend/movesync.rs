// The confirm every cross-device move waits for before a source goes.
use super::deep;
use crate::backend::copyread::FUSE_MAGIC;
use crate::backend::durable::{self, Durability};
use crate::backend::{fsinfo, regfile};
use crate::oflags::O_NOFOLLOW;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

// A durable copy confirmed its files as it wrote them and owes only its folders; any other destination confirms the bytes here.
pub(crate) fn settle<P: AsRef<Path>>(
    durability: Option<&mut Durability>,
    landed: &[P],
) -> io::Result<()> {
    match durability {
        Some(held) if held.durable => {
            let dsts: Vec<PathBuf> = landed.iter().map(|at| at.as_ref().into()).collect();
            held.flush_dirs_for_many(&dsts)
        }
        // Rclone holds the bytes in its own cache, and an fsync there would wait for the upload.
        Some(held) if held.rclone => {
            let folders: HashSet<&Path> = landed.iter().map(|at| folder_of(at.as_ref())).collect();
            folders.into_iter().try_for_each(durable::fsync_dir)
        }
        _ => confirm(landed),
    }
}

// One item is synced by itself. Several items, or a folder, take one syncfs per filesystem, since a sync per file would cost a large tree minutes.
fn confirm<P: AsRef<Path>>(landed: &[P]) -> io::Result<()> {
    if let [only] = landed
        && !only.as_ref().symlink_metadata()?.is_dir()
    {
        return sync_tree(only.as_ref())
            .and_then(|()| durable::fsync_dir(folder_of(only.as_ref())));
    }
    let mut confirmed = HashSet::new();
    for at in landed {
        let folder = folder_of(at.as_ref());
        // The kernel answers a FUSE syncfs without asking the daemon, so what landed there is synced one by one.
        if fsinfo::magic_of(folder) == Some(FUSE_MAGIC) {
            sync_tree(at.as_ref())?;
            durable::fsync_dir(folder)?;
        } else if confirmed.insert(folder.metadata()?.dev()) {
            durable::syncfs_at(folder)?;
        }
    }
    Ok(())
}

fn folder_of(landed: &Path) -> &Path {
    landed
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

// Every file under root and every folder holding one; a link, fifo or device lives in its folder's entry and is never opened.
pub(crate) fn sync_tree(root: &Path) -> io::Result<()> {
    match sync_each(root) {
        // A copy whose own mode shuts its owner out cannot be opened, so its whole filesystem answers for it.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            durable::syncfs_at(folder_of(root))
        }
        synced => synced,
    }
}

fn sync_each(root: &Path) -> io::Result<()> {
    deep::walk(root, &mut |_, at, meta| {
        if meta.is_file() {
            durable::fsync_file(regfile::open_if_regular(at, O_NOFOLLOW)?.as_file())
        } else if meta.is_dir() {
            durable::fsync_file(&super::open_dir(at)?)
        } else {
            Ok(())
        }
    })
}

#[cfg(test)]
#[path = "movesync_tests.rs"]
mod tests;
