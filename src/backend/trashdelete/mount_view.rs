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
