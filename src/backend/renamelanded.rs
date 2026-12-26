// The undo step of a rename that landed.
use crate::backend::iomount;
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

// The client words this as jobs.rename.journal, from the journal error that names the new path.
pub(crate) const NOT_UNDOABLE: &str = "renamed, but undo cannot reverse this rename";

// An answered look is recorded as it is. Only a look without an answer is asked again.
pub(super) fn step(from: &Path, to: &Path, before: ItemIdentity) -> Result<Step, FleaError> {
    undo::moved(from, to, before.clone()).or_else(|_| {
        after_silence(from, to, before).ok_or_else(|| crate::backend::opsreq::op_err("journal", &to.exact_text(), NOT_UNDOABLE))
    })
}

// The silence gave another client time to put its own item at either name, and undo moves whatever the step names, so only the item read before the rename is recorded.
fn after_silence(from: &Path, to: &Path, before: ItemIdentity) -> Option<Step> {
    let table = iomount::mount_table().ok()?;
    let (mount, remote) = table.classify_io_nofollow(to);
    let mounts = iomount::mountinfo().unwrap_or_default();
    let after = remote.then(|| read_again(to, &mount, before.on_sshfs(&mounts))).flatten()?;
    (before.unedited(&after) || before.renumbered(&after, &mounts))
        .then(|| Step::Moved { from: from.to_path_buf(), to: to.to_path_buf(), before, after, rename_fat: false })
}

// The kernel may still hold the old item's details under the new name, so the server is asked past them.
fn read_again(to: &Path, mount: &Path, sshfs: bool) -> Option<ItemIdentity> {
    let owned = to.to_path_buf();
    let look = move || {
        let fresh = || crate::backend::statx::refresh(&owned).then(|| owned.symlink_metadata().ok()).flatten();
        let meta = fresh()?;
        // sshfs remembers what it linked for 20 s and only an open asks again. A link cannot be opened, so it may be another one by now.
        if sshfs && meta.is_symlink() {
            return None;
        }
        if !sshfs || !meta.is_file() {
            return Some(meta);
        }
        let _ = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&owned);
        fresh()
    };
    let spawn = |task| std::thread::Builder::new().spawn(task).is_ok();
    iomount::read_remote_until(to, mount, "journal", None, spawn, move |_| look()).ok()?.map(|meta| ItemIdentity::record(&meta))
}

#[cfg(test)]
#[path = "renamelanded_tests.rs"]
mod tests;
