// A record is replayed by a later process, maybe on a later mount: the device number may have changed,
// and a FUSE mount may derive a file number from its path, so a renamed item reads with a new one.
use super::*;

pub(in crate::backend::trashdelete) struct MountView {
    saved_dev: u64,
    live_dev: u64,
    renumbers: bool,
}
impl MountView {
    // For records whose own replay compares the saved numbers directly.
    pub(in crate::backend::trashdelete) fn as_saved() -> Self {
        Self {
            saved_dev: 0,
            live_dev: 0,
            renumbers: false,
        }
    }
    // The caller still requires the parent's and the quarantine's file numbers to match.
    pub(super) fn of(source: &Path, saved_parent: &Identity, live_parent: &Identity) -> Self {
        if super::super::gvfs_claim::is_gvfs(source) {
            return Self::as_saved();
        }
        let fuse = source.parent().and_then(crate::backend::fsinfo::magic_of)
            == Some(crate::backend::copyread::FUSE_MAGIC);
        #[cfg(test)]
        let fuse = fuse || SIMULATED_FUSE.with(std::cell::Cell::get);
        Self {
            saved_dev: saved_parent.dev,
            live_dev: live_parent.dev,
            renumbers: fuse,
        }
    }
    // An item at the path it was reviewed at: only the device number may read differently.
    pub(in crate::backend::trashdelete) fn home(&self, mut live: Identity) -> Identity {
        if live.dev == self.live_dev {
            live.dev = self.saved_dev;
        }
        live
    }
    // An item renamed since its review. Size, time and mode are still compared by the caller.
    pub(in crate::backend::trashdelete) fn moved(
        &self,
        saved: &Identity,
        live: Identity,
    ) -> Identity {
        let mut live = self.home(live);
        if self.renumbers {
            live.ino = saved.ino;
        }
        live
    }
    // A saved identity as this mount numbers its device, for checks made against the live folder.
    pub(super) fn live(&self, saved: &Identity) -> Identity {
        let mut live = saved.clone();
        if live.dev == self.saved_dev {
            live.dev = self.live_dev;
        }
        live
    }
    // A restore's destination. A file number that cannot be trusted leaves size and time to prove it.
    pub(super) fn is_moved(&self, saved: &Identity, live: Identity) -> bool {
        let live = self.moved(saved, live);
        super::same_node(&live, saved) && (!self.renumbers || saved.matches_survivor(&live))
    }
    pub(in crate::backend::trashdelete) fn read(
        &self,
        moved: bool,
        saved: &Identity,
        live: Identity,
    ) -> Identity {
        if moved {
            self.moved(saved, live)
        } else {
            self.home(live)
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static SIMULATED_FUSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The record as an earlier mount would have written it: every saved device number is another one.
#[cfg(test)]
pub(in crate::backend::trashdelete) fn remount_record(folder: &Path, journal: &Path) {
    assert!(journal.is_absolute() && journal.starts_with(folder));
    let dev = std::os::unix::fs::MetadataExt::dev(&folder.metadata().unwrap()).to_string();
    let other: String = dev
        .chars()
        .map(|digit| if digit == '1' { '2' } else { '1' })
        .collect();
    let other_dev: u64 = other.parse().unwrap();
    let mut bytes = std::fs::read(journal).unwrap();
    let (saved, replaced) = (format!(":\"{dev},"), format!(":\"{other},"));
    let mut found = 0;
    for at in 0..bytes.len().saturating_sub(saved.len()) {
        if bytes[at..].starts_with(saved.as_bytes()) {
            bytes[at..at + saved.len()].copy_from_slice(replaced.as_bytes());
            found += 1;
        }
    }
    assert!(found > 0, "no saved device number in the record");
    // The reviewed tree holds the same number in binary.
    let dev: u64 = dev.parse().unwrap();
    let (saved, replaced) = (dev.to_le_bytes(), other_dev.to_le_bytes());
    for at in 0..bytes.len().saturating_sub(7) {
        if bytes[at..at + 8] == saved {
            bytes[at..at + 8].copy_from_slice(&replaced);
        }
    }
    std::fs::write(journal, bytes).unwrap();
}
