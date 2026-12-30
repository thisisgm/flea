// Confirm a copied folder is still what the copy left, before a move removes its source or Undo removes any of it.
use super::{Handle, Writer, decode, remove::held_entry};
use crate::backend::copyfile::{deep::{changed_since, walk_found}, held_path};
use crate::backend::copyread::FUSE_MAGIC;
use crate::backend::fsinfo::folder_magic;
use crate::backend::iomount;
use crate::backend::statx::fresh::Share;
use crate::backend::trashmanifest::Records;
use crate::backend::undo::ItemIdentity;
use crate::error::{from_io, FleaError};
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// What a move and Undo say about a drive whose type is not known.
pub(crate) const UNKNOWN_DRIVE: &str = "could not verify copied items on this drive";

// Every look at the type of the drive that holds a copy. `to` is the copy's own name, which tells whether that drive can
// stop answering. The look there is given up on after five seconds or at a cancel, and then the answer is an error.
pub(crate) fn drive_type<T: Send + 'static>(
    to: &Path,
    cancel: &AtomicBool,
    look: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    let mounts = iomount::mount_table().map_err(|e| from_io("copy", &to.to_string_lossy(), &e))?;
    iomount::call_nofollow_until(to, &mounts, "copy", cancel, look)
}

// Whether change times prove an edit under `root`. A FUSE or SMB mount can report one of its own making after the close.
// None is a drive that did not tell its type, or no folder at `root` any more, so nothing below it is verified.
pub(crate) fn times_hold(root: &Path, to: &Path, cancel: &AtomicBool) -> Option<bool> {
    let named = root.to_path_buf();
    drive_type(to, cancel, move || folder_magic(&named)).ok()?.ok()?.map(|magic| !own_times(magic))
}

pub(crate) fn own_times(magic: i64) -> bool {
    const SMB: [i64; 3] = [0xFF53_4D42, 0xFE53_4D42, 0x517B];
    magic == FUSE_MAGIC || SMB.contains(&magic)
}

pub(crate) enum Tree {
    Untouched,
    // The first item that is not what the copy left, by its path below the root.
    Changed(PathBuf),
    Unreadable,
}

// Every record is read and compared before the caller removes the first item. `found` is how many items the tree holds,
// and `times` is what times_hold said of its drive.
pub(crate) fn check_owned(handle: &Handle, root: &Path, share: Share, (found, times): (usize, bool)) -> Tree {
    let Ok(Some(records)) = handle.records() else { return Tree::Unreadable };
    if share == Share::Other && found > handle.count {
        return Tree::Changed(PathBuf::new());
    }
    // An sshfs look leaves a second name for a moment, so each file there is asked for only as it goes.
    let share = if share == Share::Sshfs { Share::Other } else { share };
    first_changed(&records, root, (share, times), &AtomicBool::new(false))
}

// A cancelled look proves nothing, so it answers Unreadable.
fn first_changed(records: &Records, root: &Path, (share, times): (Share, bool), cancel: &AtomicBool) -> Tree {
    let mut offset = records.start();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Tree::Unreadable;
        }
        let bytes = match records.next(&mut offset) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Tree::Untouched,
            Err(_) => return Tree::Unreadable,
        };
        let Some(record) = decode(&bytes) else {
            return Tree::Unreadable;
        };
        let same = held_entry(root, &record.rel)
            .and_then(|(path, _parent)| share.look(&path, record.identity().is_dir()))
            .is_ok_and(|(meta, ino)| record.untouched(&ItemIdentity::looked(&meta, ino), times));
        if !same {
            return Tree::Changed(record.rel);
        }
    }
}

// What the records say about a landed tree before a move removes its source.
pub(crate) enum Verdict {
    // Every recorded item is as the copy left it. Some is the root's identity after its mode was lent and put back.
    Verified(Option<ItemIdentity>),
    // No usable records: past the caps, no store, or a store that ran out of room. The whole tree has to be checked.
    Fallback,
    // An item differs, or the records or the tree could not be read.
    Rejected(io::Error),
}

impl Writer {
    // Whether the records name every item the copy made and can still be read.
    pub(crate) fn usable(&mut self) -> bool {
        self.flush();
        !self.overflow && self.failed.is_none() && self.count > 0
    }

    // Whether the tree holds every recorded item as it was left and nothing else. The look ends at the first item more
    // than was recorded and at a cancel, so it never outgrows the record caps. Without usable records, or on a drive that
    // does not tell its type, the tree is Unreadable. A folder's names count as it is read, before they are kept.
    pub(crate) fn holds_only(&mut self, root: &Path, cancel: &AtomicBool) -> Tree {
        if !self.usable() {
            return Tree::Unreadable;
        }
        let held = self.inner.lock().unwrap_or_else(|e| e.into_inner()).range(self.start, self.end);
        let Ok(records) = held else { return Tree::Unreadable };
        // Asked first, because the walk has no limit of its own on a drive that stopped answering.
        let Some(times) = times_hold(root, &self.root, cancel) else { return Tree::Unreadable };
        // The root is the first of the items recorded, and the walk shows it last.
        let (mut named, mut found) = (1, 0);
        let more = || io::Error::from(io::ErrorKind::Interrupted);
        let walked = walk_found(root, &mut || {
            named += 1;
            if named > self.count || cancel.load(Ordering::Relaxed) { Err(more()) } else { Ok(()) }
        }, &mut |_, _, _| {
            found += 1;
            if found > self.count || cancel.load(Ordering::Relaxed) { Err(more()) } else { Ok(()) }
        });
        if cancel.load(Ordering::Relaxed) || walked.is_err() && named.max(found) <= self.count {
            return Tree::Unreadable;
        }
        if named > self.count {
            return Tree::Changed(PathBuf::new());
        }
        if found != self.count {
            return Tree::Changed(PathBuf::new());
        }
        first_changed(&records, root, (Share::Other, times), cancel)
    }

    pub(crate) fn verify(&mut self, root: &Path, cancel: &AtomicBool) -> Verdict {
        let usable = self.usable();
        if let Some(error) = &self.failed {
            eprintln!("flea: {error}");
        }
        if !usable {
            return Verdict::Fallback;
        }
        self.compare(root, cancel).map_or_else(Verdict::Rejected, Verdict::Verified)
    }

    fn compare(&self, root: &Path, cancel: &AtomicBool) -> io::Result<Option<ItemIdentity>> {
        let times = times_hold(root, &self.root, cancel).ok_or_else(|| io::Error::other(UNKNOWN_DRIVE))?;
        let records = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner
                .range(self.start, self.end)
                .map_err(io::Error::other)?
        };
        let mut offset = records.start();
        let mut root_mode = None;
        while let Some(bytes) = records.next(&mut offset).map_err(io::Error::other)? {
            let record = decode(&bytes).ok_or_else(changed_since)?;
            let (path, _parent) = held_entry(root, &record.rel)?;
            let meta = path.symlink_metadata()?;
            if !record.untouched(&ItemIdentity::record(&meta), times) {
                return Err(changed_since());
            }
            if record.rel.as_os_str().is_empty() && self.count > 1 && meta.mode() & 0o100 == 0 {
                root_mode = Some(SearchMode::lend(root, &record.identity())?);
            }
        }
        root_mode.map(SearchMode::restore).transpose()
    }
}

// The drive can land a root with mode 000. Lend search permission to that verified inode while checking its children.
struct SearchMode {
    dir: File,
    mode: u32,
}

impl SearchMode {
    fn lend(path: &Path, expected: &ItemIdentity) -> io::Result<Self> {
        use crate::oflags::{O_DIRECTORY, O_NOFOLLOW, O_PATH};
        let dir = OpenOptions::new()
            .read(true)
            .custom_flags(O_DIRECTORY | O_NOFOLLOW | O_PATH)
            .open(path)?;
        let meta = dir.metadata()?;
        if !expected.same_item(&ItemIdentity::record(&meta)) {
            return Err(changed_since());
        }
        let mode = meta.mode() & 0o7777;
        std::fs::set_permissions(held_path(&dir), Permissions::from_mode(mode | 0o100))?;
        Ok(Self { dir, mode })
    }

    fn restore(self) -> io::Result<ItemIdentity> {
        self.restore_mode()?;
        Ok(ItemIdentity::record(&self.dir.metadata()?))
    }

    fn restore_mode(&self) -> io::Result<()> {
        if self.dir.metadata()?.mode() & 0o7777 == (self.mode | 0o100) {
            std::fs::set_permissions(held_path(&self.dir), Permissions::from_mode(self.mode))?;
        }
        Ok(())
    }
}

impl Drop for SearchMode {
    fn drop(&mut self) {
        let _ = self.restore_mode();
    }
}
