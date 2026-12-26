// The undo step of a rename that landed.
use crate::backend::iomount::{self, STUCK_TTL};
use crate::backend::undo::{self, ItemIdentity, Step};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// A rename a server held for this long gave another client time to put its own item at either name.
const PAUSE: Duration = Duration::from_secs(1);
// The client words this as jobs.rename.journal, from the journal error that names the new path.
pub(crate) const NOT_UNDOABLE: &str = "renamed, but undo cannot reverse this rename";

// After a pause only the item read before the rename is recorded, since undo moves whatever the step names.
pub(super) fn step(from: &Path, to: &Path, before: ItemIdentity, asked: Instant) -> Result<Step, FleaError> {
    #[cfg(test)]
    tests::before_last_look(to);
    // Read before the clock, since a pause can fall into this look as well.
    let landed = undo::moved(from, to, before.clone()).ok();
    let recorded = match paused_mount(to, asked) {
        None => landed,
        Some(mount) => {
            let mounts = iomount::mountinfo().unwrap_or_default();
            read_again(to, &mount, before.on_sshfs(&mounts))
                .filter(|after| before.unedited(after) || before.renumbered(after, &mounts))
                .map(|after| Step::Moved { from: from.to_path_buf(), to: to.to_path_buf(), before, after, rename_fat: false })
        }
    };
    recorded.ok_or_else(|| crate::backend::opsreq::op_err("journal", &to.exact_text(), NOT_UNDOABLE))
}

// A stuck mark set while the rename was out, or a server that keeps its numbers or is sshfs and took a pause to answer. Other mounts may rename by a long copy, which is no pause.
fn paused_mount(to: &Path, asked: Instant) -> Option<PathBuf> {
    let slow = asked.elapsed() >= PAUSE;
    if !slow && !iomount::any_stuck() {
        return None;
    }
    let table = iomount::mount_table().ok()?;
    let (mount, remote) = table.classify_io_nofollow(to);
    let compares = || table.enclosing_raw(&mount).is_some_and(|entry| {
        entry.is_network() && (!entry.fstype().starts_with("fuse.") || entry.fstype() == "fuse.sshfs")
    });
    (remote && (iomount::is_stuck(&mount, STUCK_TTL) || (slow && compares()))).then(|| mount.into_owned())
}

// The kernel may still hold the old item's details under the new name, so the server is asked past them.
fn read_again(to: &Path, mount: &Path, sshfs: bool) -> Option<ItemIdentity> {
    let owned = to.to_path_buf();
    let look = move || {
        let fresh = || crate::backend::statx::refresh(&owned).then(|| owned.symlink_metadata().ok()).flatten();
        let meta = fresh()?;
        if !sshfs || !meta.is_file() {
            return Some(meta);
        }
        // sshfs remembers what it linked for 20 s and only an open asks again, so a link is compared as sshfs remembers it.
        let _ = File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&owned);
        fresh()
    };
    let spawn = |task| std::thread::Builder::new().spawn(task).is_ok();
    iomount::read_remote_until(to, mount, "journal", None, spawn, move |_| look()).ok()?.map(|meta| ItemIdentity::record(&meta))
}

#[cfg(test)]
#[path = "renamelanded_tests.rs"]
mod tests;
