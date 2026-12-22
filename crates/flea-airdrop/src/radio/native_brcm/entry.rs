//! What is known of one AWDL peer, and what of it is ours.

use crate::radio::types::MacAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    /// Registered here, or by a dead session on a radio turned on here, and
    /// removed here. So is one whose registering got no answer, until a read
    /// says it isn't there.
    Ours,
    /// Registered by whoever brought the interface up, and left to them.
    Theirs,
    /// Not registered: there was no room, the firmware refused it, or what
    /// it holds isn't known yet. The next read tries again.
    Nobody,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) mac: MacAddr,
    pub(super) holder: Holder,
    /// Its neighbour entry was put in here, or may have been, whoever
    /// registered it, and is ours to take out until that has worked.
    pub(super) pinned: bool,
    pub(super) missed: u32,
}

impl Entry {
    pub(super) fn new(mac: MacAddr) -> Self {
        Entry {
            mac,
            holder: Holder::Nobody,
            pinned: false,
            missed: 0,
        }
    }

    /// Something of it is still ours to take out.
    pub(super) fn undone(&self) -> bool {
        self.pinned || self.holder == Holder::Ours
    }

    /// It fills a place, the owner's too, or has something of ours.
    pub(super) fn held(&self) -> bool {
        self.pinned || self.holder != Holder::Nobody
    }
}
