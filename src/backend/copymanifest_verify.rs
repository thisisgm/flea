// Confirm a copied folder is still what the copy left, before a move removes its source or Undo removes any of it.
use super::{Handle, Writer, decode, remove::held_entry};
use crate::backend::copyfile::{deep::{changed_since, walk_exact}, held_path};
use crate::backend::copyfile::proof::Readback;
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

// Every record is read and compared before the caller removes the first item. The caller has counted what the tree holds, and
// `times` is what times_hold said of its drive.
pub(crate) fn check_owned(handle: &Handle, root: &Path, share: Share, times: bool) -> Tree {
    let Ok(Some(records)) = handle.records() else { return Tree::Unreadable };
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
        let Ok((path, _parent)) = held_entry(root, &record.rel) else { return Tree::Changed(record.rel) };
        let Ok((meta, ino)) = share.look(&path, record.identity().is_dir()) else { return Tree::Changed(record.rel) };
        let now = ItemIdentity::looked(&meta, ino);
        if !record.untouched(&now, times) {
            return Tree::Changed(record.rel);
        }
        match record.content_matches(&path, &now, times, Readback::Active(cancel)) {
            Ok(true) => {}
            Ok(false) => return Tree::Changed(record.rel),
            Err(_) => return Tree::Unreadable,
        }
    }
}

// What the records say about a landed tree before a move removes its source.
pub(crate) enum Verdict {
    // Every recorded item is as the copy left it. Some is the root's identity after its mode was lent and put back.
    Verified(Option<ItemIdentity>),
    // No usable records: past the caps, no store, or a store that ran out of room. Nothing can be removed.
    Fallback,
    // An item differs, or the records or the tree could not be read.
    Rejected(io::Error, Option<ItemIdentity>),
    // The output contains bytes we could not prove, so even partial Undo has no authority.
    ContentUnverified,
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
        let walked = walk_exact(root, (self.count, cancel), &mut |_, _, _| Ok(()));
        match walked {
            Err(_) => Tree::Unreadable,
            Ok(_) if cancel.load(Ordering::Relaxed) => Tree::Unreadable,
            Ok(false) => Tree::Changed(PathBuf::new()),
            Ok(true) => first_changed(&records, root, (Share::Other, times), cancel),
        }
    }

    pub(crate) fn verify(&mut self, root: &Path, cancel: &AtomicBool) -> Verdict {
        let usable = self.usable();
        if let Some(error) = &self.failed {
            eprintln!("flea: {error}");
        }
        if !usable {
            return Verdict::Fallback;
        }
        let mut root_mode = None;
        let checked = self.compare(root, cancel, &mut root_mode);
        let restored = root_mode.map(|mode| mode.restore(root)).transpose();
        if matches!(checked, Ok(false)) {
            return Verdict::ContentUnverified;
        }
        match restored {
            Ok(restored) => match checked {
                Ok(_) => Verdict::Verified(restored.flatten()),
                Err(error) if crate::backend::copyfile::deep::is_changed(&error) => Verdict::Rejected(error, None),
                Err(error) => Verdict::Rejected(error, restored.flatten()),
            },
            Err(error) => Verdict::Rejected(checked.err().unwrap_or(error), None),
        }
    }

    fn compare(&self, root: &Path, cancel: &AtomicBool, root_mode: &mut Option<SearchMode>) -> io::Result<bool> {
        let readback = Readback::Active(cancel);
        let times = times_hold(root, &self.root, cancel).ok_or_else(|| io::Error::other(UNKNOWN_DRIVE))?;
        let records = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner
                .range(self.start, self.end)
                .map_err(io::Error::other)?
        };
        let mut offset = records.start();
        while let Some(bytes) = records.next(&mut offset).map_err(io::Error::other)? {
            readback.running()?;
            let record = decode(&bytes).ok_or_else(changed_since)?;
            let (path, _parent) = held_entry(root, &record.rel)?;
            let meta = path.symlink_metadata()?;
            let now = ItemIdentity::record(&meta);
            if !record.untouched(&now, times) {
                return Err(changed_since());
            }
            if !record.content_matches(&path, &now, times, readback)? {
                return Ok(false);
            }
            if record.rel.as_os_str().is_empty() && self.count > 1 && meta.mode() & 0o100 == 0 {
                *root_mode = Some(SearchMode::lend(root, &record.identity())?);
                #[cfg(test)]
                if let Some(hook) = tests::AFTER_LEND.with(|slot| slot.take()) {
                    hook();
                }
            }
        }
        readback.running()?;
        Ok(true)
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

    fn restore(self, root: &Path) -> io::Result<Option<ItemIdentity>> {
        if !self.restore_mode()? {
            return Ok(None);
        }
        let restored = ItemIdentity::record(&self.dir.metadata()?);
        let named = ItemIdentity::record(&root.symlink_metadata()?);
        Ok(restored.unchanged_for_move(&named).then_some(restored))
    }

    fn restore_mode(&self) -> io::Result<bool> {
        if self.dir.metadata()?.mode() & 0o7777 != (self.mode | 0o100) {
            return Ok(false);
        }
        std::fs::set_permissions(held_path(&self.dir), Permissions::from_mode(self.mode))?;
        Ok(true)
    }
}

impl Drop for SearchMode {
    fn drop(&mut self) {
        let _ = self.restore_mode();
    }
}

#[cfg(test)]
#[path = "copymanifest_verify_tests.rs"]
mod tests;
