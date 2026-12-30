// The undo step of a rename that landed.
use crate::backend::iomount;
use crate::backend::mountinfo::is_fuse_fstype;
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::path::Path;

// The client words this as jobs.rename.journal, from the journal error that names the new path.
pub(crate) const NOT_UNDOABLE: &str = "renamed, but undo cannot reverse this rename";

// Distinguish an answered negative lookup (usually ENOENT) from a missed deadline.
pub(super) fn target(path: &Path) -> Result<Option<ItemIdentity>, FleaError> {
    let owned = path.to_path_buf();
    iomount::call_nofollow(path, &iomount::mount_body(), "journal", move || {
        owned.symlink_metadata().ok().map(|meta| ItemIdentity::record(&meta))
    })
}

// A mark left by the case check predates the rename. Give the first look after it
// its own bound. A silence after the rename still requires independent proof.
pub(super) fn step(from: &Path, to: &Path, at: &Path, before: ItemIdentity, paused: bool) -> Result<Step, FleaError> {
    let refused = || crate::backend::opsreq::op_err("journal", &to.exact_text(), NOT_UNDOABLE);
    if paused {
        let table = iomount::mount_table().map_err(|_| refused())?;
        let (mount, remote) = table.classify_io_nofollow(at);
        if remote {
            let owned = at.to_path_buf();
            let after = iomount::read_remote_until(at, &mount, "journal", (None, iomount::CALL_DEADLINE), None, move || {
                owned.symlink_metadata().ok().map(|meta| ItemIdentity::record(&meta))
            }).ok().flatten().ok_or_else(refused)?;
            // This is the first answer after the operation. SSHFS can number a
            // new name differently, even when the rename returned success.
            if !before.unedited(&after) && !before.renumbered(&after, &iomount::mount_body()) {
                return Err(refused());
            }
            return Ok(undo::moved_with_identity(from, to, before, after));
        }
    }
    match ItemIdentity::inspect(at) {
        Ok(after) => Ok(undo::moved_with_identity(from, to, before, after)),
        Err(_) => after_silence(from, to, before).ok_or_else(refused),
    }
}

// The silence gave another client time to put its own item at either name, and undo moves whatever the step names, so only the item read before the rename is recorded.
fn after_silence(from: &Path, to: &Path, before: ItemIdentity) -> Option<Step> {
    let mounts = iomount::mount_snapshot().ok()?;
    let (mount, remote) = mounts.table.classify_io_nofollow(to);
    // FUSE can reuse a synthetic inode for a different item or answer from its own cache.
    if !remote || before.on_fuse(&mounts.body)
        || mounts.table.enclosing_raw(&mount).is_some_and(|entry| is_fuse_fstype(entry.fstype()))
    {
        return None;
    }
    let after = read_again(to, &mount)?;
    before.unedited(&after).then(|| undo::moved_with_identity(from, to, before, after))
}

// The kernel may still hold the old item's details under the new name, so the server is asked past them.
fn read_again(to: &Path, mount: &Path) -> Option<ItemIdentity> {
    let owned = to.to_path_buf();
    let meta = iomount::read_remote_until(to, mount, "journal", (None, iomount::CALL_DEADLINE), None, move || {
        crate::backend::statx::refresh(&owned).then(|| owned.symlink_metadata().ok()).flatten()
    }).ok()??;
    Some(ItemIdentity::record(&meta))
}

#[cfg(test)]
#[path = "renamelanded_tests.rs"]
mod tests;
