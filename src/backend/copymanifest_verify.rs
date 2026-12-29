// Confirm a copied folder is still what the copy left, before a move removes its source or Undo removes any of it.
use super::{Handle, Writer, decode, remove::held_entry};
use crate::backend::copyfile::{deep::{changed_since, walk}, held_path};
use crate::backend::copyread::FUSE_MAGIC;
use crate::backend::statx::fresh::Share;
use crate::backend::trashmanifest::Records;
use crate::backend::undo::ItemIdentity;
use std::fs::{File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

// A FUSE or SMB mount can report a change time of its own making after the close, so it proves no edit there.
pub(crate) fn times_hold(root: &Path) -> bool {
    crate::backend::fsinfo::magic_of(root).is_some_and(|magic| !own_times(magic))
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

// Every record is read and compared before the caller removes the first item. `found` is how many items the tree holds.
pub(crate) fn check_owned(handle: &Handle, root: &Path, share: Share, found: usize) -> Tree {
    let Ok(Some(records)) = handle.records() else { return Tree::Unreadable };
    if share == Share::Other && found > handle.count {
        return Tree::Changed(PathBuf::new());
    }
    // An sshfs look leaves a second name for a moment, so each file there is asked for only as it goes.
    let share = if share == Share::Sshfs { Share::Other } else { share };
    first_changed(&records, root, share, &AtomicBool::new(false))
}

// A cancelled look proves nothing, so it answers Unreadable.
fn first_changed(records: &Records, root: &Path, share: Share, cancel: &AtomicBool) -> Tree {
    let times = times_hold(root);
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
    // than was recorded and at a cancel, so it never outgrows the record caps. Without usable records it is false.
    pub(crate) fn holds_only(&mut self, root: &Path, cancel: &AtomicBool) -> bool {
        if !self.usable() {
            return false;
        }
        let held = self.inner.lock().unwrap_or_else(|e| e.into_inner()).range(self.start, self.end);
        let Ok(records) = held else { return false };
        let mut found = 0;
        let walked = walk(root, &mut |_, _, _| {
            found += 1;
            if found > self.count || cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            Ok(())
        });
        walked.is_ok() && found == self.count && matches!(first_changed(&records, root, Share::Other, cancel), Tree::Untouched)
    }

    pub(crate) fn verify(&mut self, root: &Path) -> Verdict {
        let usable = self.usable();
        if let Some(error) = &self.failed {
            eprintln!("flea: {error}");
        }
        if !usable {
            return Verdict::Fallback;
        }
        self.compare(root).map_or_else(Verdict::Rejected, Verdict::Verified)
    }

    fn compare(&self, root: &Path) -> io::Result<Option<ItemIdentity>> {
        let times = times_hold(root);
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
