// A reviewed folder without its owner write bit is lent that bit while Flea moves items out of it, then has its reviewed mode back.
use super::*;
use crate::backend::trashmanifest::log;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;

#[path = "lend_emptying.rs"]
mod emptying;
pub(super) use emptying::{Emptying, Holder};
#[path = "lend_marks.rs"]
mod marks;
pub(super) use marks::take_back_all;

const OWNER_WRITE: u32 = 0o200;
const SET_GROUP: u32 = 0o2000;
const PERMISSIONS: u32 = 0o7777;

impl Identity {
    fn locked(&self) -> bool {
        self.directory() && self.mode & OWNER_WRITE == 0
    }
}

// fchmod on the held folder, so no name is followed and nothing but that folder can change.
fn chmod(dir: &File, mode: u32) -> std::io::Result<()> {
    dir.set_permissions(Permissions::from_mode(mode & PERMISSIONS))
}
// A marker may go only once its folder's mode is on the disk, or a power loss could keep the lent bit and lose the marker.
fn sync_restored(dir: &File) -> std::io::Result<()> {
    #[cfg(test)]
    tests::flush::restored()?;
    dir.sync_all()
}
// The kernel clears setgid on any chmod by an owner outside the folder's group, who then cannot set it again.
fn keeps_set_group(now: &Metadata) -> bool {
    #[cfg(test)]
    if tests::outside_every_group() {
        return now.mode() & SET_GROUP == 0;
    }
    now.mode() & SET_GROUP == 0 || crate::runid::caller_in_group(now.gid())
}

// A locked folder held open since it matched its review; a replacement at its name is never this one.
pub(super) struct Folder {
    dir: File,
    mode: u32,
    // The offset of the folder's record in the reviewed tree, which names it to recovery.
    at: u64,
    quarantine: File,
    marker: Option<OsString>,
    marked: bool,
}
impl Folder {
    pub(super) fn reviewed(
        dir: File,
        reviewed: &Identity,
        at: u64,
        quarantine: &File,
    ) -> Option<Self> {
        Self::open_reviewed(dir, reviewed, at, quarantine, false)
    }

    // The caller has matched the kernel inode and this descriptor pins it.
    pub(super) fn marked(
        dir: File,
        reviewed: &Identity,
        at: u64,
        quarantine: &File,
    ) -> Option<Self> {
        Self::open_reviewed(dir, reviewed, at, quarantine, true)
    }

    fn open_reviewed(
        dir: File,
        reviewed: &Identity,
        at: u64,
        quarantine: &File,
        marked: bool,
    ) -> Option<Self> {
        if !reviewed.locked() {
            return None;
        }
        let current = Identity::of(&dir.metadata().ok()?);
        same_folder(reviewed, &current, marked).then_some(())?;
        Some(Self {
            dir,
            mode: reviewed.mode,
            at,
            quarantine: quarantine.try_clone().ok()?,
            marker: None,
            marked,
        })
    }
    // A mode changed since the review is somebody else's, so it is neither lent to nor put back.
    fn lendable(&self) -> Option<Metadata> {
        let now = self.dir.metadata().ok()?;
        (now.mode() == self.mode && keeps_set_group(&now)).then_some(now)
    }
    fn lend(&mut self) -> bool {
        if self.marker.is_some() {
            return true;
        }
        let Some(now) = self.lendable() else {
            return false;
        };
        let marker = marks::name(self.at, &now);
        if let Err(error) = marks::leave(&self.quarantine, &marker) {
            log(&format!("Could not record a lent Trash folder: {error}"));
            return false;
        }
        #[cfg(test)]
        tests::crash_point();
        #[cfg(test)]
        tests::marker_synced();
        // The sync takes as long as the disk does, so the held folder is checked again right before its fchmod.
        let unchanged = self
            .lendable()
            .is_some_and(|held| {
                now.uid() == held.uid()
                    && now.gid() == held.gid()
                    && same_folder(&Identity::of(&now), &Identity::of(&held), self.marked)
            });
        let lent = unchanged && chmod(&self.dir, self.mode | OWNER_WRITE).is_ok();
        if lent {
            self.marker = Some(marker);
        } else if let Err(error) = remove_at(&self.quarantine, &marker, false) {
            // Only the marker goes: a bit that is on here was set by somebody else.
            log(&format!("Could not clear a recovery marker: {error}"));
        }
        #[cfg(test)]
        tests::crash_point();
        lent
    }
    // A mode left lent fails the next identity check and keeps its marker, so recovery can still put it back.
    fn give_back(&mut self) {
        // A test's panic stands for a killed process, which gives nothing back.
        #[cfg(test)]
        if std::thread::panicking() {
            return;
        }
        let Some(marker) = self.marker.take() else {
            return;
        };
        let returned = self.dir.metadata().and_then(|now| {
            if now.mode() == self.mode | OWNER_WRITE {
                chmod(&self.dir, self.mode)?;
            }
            sync_restored(&self.dir)?;
            #[cfg(test)]
            tests::crash_point();
            remove_at(&self.quarantine, &marker, false)
        });
        if let Err(error) = returned {
            log(&format!(
                "Could not put a Trash folder's mode back: {error}"
            ));
        }
    }
}
fn same_folder(reviewed: &Identity, current: &Identity, marked: bool) -> bool {
    reviewed.dev == current.dev
        && reviewed.mode == current.mode
        && (marked || reviewed.ino == current.ino)
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.give_back();
    }
}

// The locked folders one rename needs: the one that holds the item, and the item itself, whose ".." the rename rewrites.
type RenameFn = fn(&File, &OsStr, &File, &OsStr) -> Result<(), (ErrorKind, String)>;

#[derive(Default)]
pub(super) struct Locked<'a> {
    holder: Option<Holder<'a>>,
    item: Option<Folder>,
}
impl<'a> Locked<'a> {
    pub(super) fn item(
        parent: &File,
        name: &OsStr,
        reviewed: &Identity,
        at: u64,
        quarantine: &File,
    ) -> Self {
        let item = reviewed
            .locked()
            .then(|| open_dir(&fd_path(parent, name)).ok())
            .flatten()
            .and_then(|dir| Folder::reviewed(dir, reviewed, at, quarantine));
        Self { holder: None, item }
    }
    pub(super) fn held_item(
        held: &super::file_claim::FileClaim,
        at: u64,
        quarantine: &File,
    ) -> Self {
        let reviewed = held.expected();
        let item = reviewed
            .locked()
            .then(|| held.held_directory().ok())
            .flatten()
            .and_then(|dir| Folder::marked(dir, reviewed, at, quarantine));
        Self { holder: None, item }
    }
    pub(super) fn within(self, holder: Option<Holder<'a>>) -> Self {
        Self { holder, ..self }
    }
    // Nothing is looked up or lent until the kernel refuses the rename, and a folder of another owner keeps that refusal.
    // The item has its mode back before its identity is read again; its holder keeps the bit until the removal leaves it.
    pub(super) fn rename(
        &mut self,
        from: &File,
        old: &OsStr,
        to: &File,
        new: &OsStr,
    ) -> Result<(), String> {
        self.rename_with(from, old, to, new, rename_claim)
            .map_err(|(_, reason)| reason)
    }
    pub(super) fn claim_rename(
        &mut self,
        from: &File,
        old: &OsStr,
        to: &File,
        new: &OsStr,
    ) -> Result<(), String> {
        self.claim_rename_kind(from, old, to, new)
            .map_err(|(_, reason)| reason)
    }
    pub(super) fn claim_rename_kind(
        &mut self,
        from: &File,
        old: &OsStr,
        to: &File,
        new: &OsStr,
    ) -> Result<(), (ErrorKind, String)> {
        self.rename_with(from, old, to, new, claim_rename_raw)
    }
    fn rename_with(
        &mut self,
        from: &File,
        old: &OsStr,
        to: &File,
        new: &OsStr,
        move_fn: RenameFn,
    ) -> Result<(), (ErrorKind, String)> {
        #[cfg(test)]
        directory_tests::renamed();
        let refused = match move_fn(from, old, to, new) {
            Err((ErrorKind::PermissionDenied, reason)) => reason,
            other => return other,
        };
        let mut locked: Vec<&mut Folder> = self
            .holder
            .as_mut()
            .and_then(Holder::folder)
            .into_iter()
            .chain(&mut self.item)
            .collect();
        if locked.is_empty() || !locked.iter_mut().all(|folder| folder.lend()) {
            return Err((ErrorKind::PermissionDenied, refused));
        }
        let moved = move_fn(from, old, to, new);
        #[cfg(test)]
        tests::crash_point();
        if let Some(item) = &mut self.item {
            item.give_back();
        }
        moved
    }
}

#[cfg(test)]
#[path = "lend_tests.rs"]
mod tests;
