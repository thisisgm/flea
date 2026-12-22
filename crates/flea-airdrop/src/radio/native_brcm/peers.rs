//! The AWDL peers a native link can reach. The firmware hears them but only
//! sends to the ones registered with it, and neighbour discovery doesn't
//! cross `awdl0`, so each peer heard is registered and gets a neighbour entry
//! (NET-2). The interface can be shared, so what was there already stays, and
//! only what was put in here goes once the peer has. What that is goes into
//! the [`Ledger`] first, for when the process is killed.
//!
//! The entry is permanent, and taken out here, only on a radio turned on
//! here. The kernel can't be asked to take out an entry only if it's still
//! ours, so a shared one gets entries the kernel drops by itself.

use std::io;

use super::entry::{Entry, Holder};
use super::ledger::{Held, Ledger};
use crate::radio::brcm::iovar::Firmware;
use crate::radio::brcm::wire;
use crate::radio::netlink::refused;
use crate::radio::types::{MacAddr, PeerInfo};

/// Room for the firmware's peer tables.
const TABLE: usize = 1024;
/// Reads a peer can miss before it's gone: 30 s, as peers skip windows.
const GONE: u32 = 15;
/// Reads a peer has missed before a new one may take its place.
const REPLACEABLE: u32 = 3;
/// Goes at taking everything out in the end, when no read will follow.
const CLEAR_TRIES: u32 = 3;
/// Neighbour entries that can be ours at once. Peers change address, so ones
/// that won't go would pile up, each tried again on every read.
pub(super) const MAX_PINS: usize = 64;

pub(super) struct Peers<F: Firmware> {
    firmware: F,
    ledger: Ledger,
    own: MacAddr,
    /// Somebody else brought the interface up, and can register and remove
    /// peers of their own at any time.
    shared: bool,
    /// What the firmware has registered is known, so a free place really is
    /// one. On a radio turned on here that lasts, as only this registers there.
    surveyed: bool,
    /// A removal failed on a radio turned on here, or a registration got no
    /// answer. The peer counts, but may not be there, so the next poll reads
    /// the registrations again.
    resurvey: bool,
    entries: Vec<Entry>,
    /// The service payload last asked for, taken or not. Empty is none.
    asked: Vec<u8>,
    /// The one the firmware took last, ours to take out while not empty, and
    /// whether that was the headed form. A refused write leaves it there. One
    /// without an answer leaves none known here, and is ours to take out too.
    loaded: (Option<Vec<u8>>, bool),
}

impl<F: Firmware> Peers<F> {
    /// `activated` says AWDL was turned on here. What the firmware still has
    /// registered is then a dead session's and goes; on a radio that was
    /// running it belongs to its owner and stays, but for what `ledger` says
    /// a dead session put there.
    pub(super) fn restore(firmware: F, own: MacAddr, activated: bool, ledger: Ledger) -> Self {
        let mut peers = Peers {
            firmware,
            ledger,
            own,
            shared: !activated,
            surveyed: false,
            resurvey: false,
            entries: Vec::new(),
            asked: Vec::new(),
            loaded: (Some(Vec::new()), false),
        };
        peers.adopt();
        if activated {
            peers.survey();
        }
        peers
    }

    /// Takes over what a dead session recorded, and takes it out. What won't
    /// go, or can't be told yet, stays ours like any other removal that failed.
    fn adopt(&mut self) {
        for held in self.ledger.held() {
            let mut entry = Entry::new(held.mac);
            if held.registered {
                entry.holder = Holder::Ours;
            }
            entry.pinned = held.neighbour.is_some();
            self.entries.push(entry);
        }
        if !self.entries.is_empty() {
            self.survey();
            for at in 0..self.entries.len() {
                self.peer_down(at);
            }
            self.entries.retain(Entry::held);
        }
    }

    /// Has the ledger say what is ours now, and returns whether it does.
    /// Nothing is put in before it does, or dropped from it before it's out.
    fn record(&mut self) -> bool {
        let ours = self.entries.iter().filter(|entry| entry.undone());
        let held = ours.map(|entry| Held {
            mac: entry.mac,
            registered: entry.holder == Holder::Ours,
            neighbour: entry.pinned.then(|| entry.mac.link_local()),
        });
        self.ledger.save(held.collect())
    }

    /// The peers the firmware says it has registered, and whether it said all
    /// of them.
    fn registered(&mut self) -> (Vec<MacAddr>, bool) {
        match self.firmware.get(wire::PEER_OP, TABLE) {
            Ok(table) => wire::registered(&table),
            Err(error) => {
                tracing::debug!("the registered AWDL peers: {error}");
                (Vec::new(), false)
            }
        }
    }

    /// Brings what is known of the firmware's registrations up to date: one
    /// that's gone, whoever made it, frees its place, and one not made here
    /// is the owner's, or a dead session's to remove. If the firmware won't
    /// give all of them no entry changes, and on a shared radio, or before the
    /// first whole read, nothing is registered here until it does. A radio
    /// turned on here has no other owner, so it's read again only after that,
    /// or for a `resurvey`.
    fn survey(&mut self) {
        if self.surveyed && !self.shared && !self.resurvey {
            return;
        }
        let (registered, all) = self.registered();
        if !all {
            self.surveyed &= !self.shared;
            return;
        }
        self.surveyed = true;
        self.resurvey = false;
        for entry in &mut self.entries {
            if !registered.contains(&entry.mac) {
                entry.holder = Holder::Nobody;
            }
        }
        for mac in registered {
            let at = self.position(mac);
            if self.entries[at].holder != Holder::Nobody {
                continue;
            }
            if self.shared {
                self.entries[at].holder = Holder::Theirs;
            } else {
                self.entries[at].holder = Holder::Ours;
                self.unregister(at);
            }
        }
        // Here, as the read of who's near can fail while the owner's change.
        self.entries.retain(Entry::held);
    }

    /// Where a peer is in `entries`, which it joins if it is new.
    fn position(&mut self, mac: MacAddr) -> usize {
        let known = self.entries.iter().position(|entry| entry.mac == mac);
        known.unwrap_or_else(|| {
            self.entries.push(Entry::new(mac));
            self.entries.len() - 1
        })
    }

    /// Reads who is near, and registers and forgets peers to match. A failed
    /// read changes nothing.
    pub(super) fn poll(&mut self) -> io::Result<Vec<PeerInfo>> {
        self.survey();
        self.record();
        let table = self.firmware.get(wire::ADVERTISERS, TABLE)?;
        let near = wire::advertisers(&table, self.own);
        for entry in &mut self.entries {
            entry.missed = if near.iter().any(|peer| peer.mac == entry.mac) {
                0
            } else {
                entry.missed.saturating_add(1)
            };
        }
        for at in 0..self.entries.len() {
            if self.entries[at].missed >= GONE {
                self.peer_down(at);
            }
        }
        self.entries.retain(Entry::held);
        for peer in &near {
            self.peer_up(peer.mac);
        }
        Ok(near)
    }

    fn peer_up(&mut self, mac: MacAddr) {
        let at = self.position(mac);
        let unheld = self.entries[at].holder == Holder::Nobody;
        if self.surveyed && unheld && self.make_room() {
            self.entries[at].holder = Holder::Ours;
            if !(self.record() && self.register(mac)) {
                self.entries[at].holder = Holder::Nobody;
                self.record();
            }
        }
        if self.shared {
            if let Err(error) = self.firmware.offer(mac) {
                tracing::debug!("no neighbour entry for {mac}: {error}");
            }
        } else {
            self.pin(at);
        }
    }

    /// Pins a peer's neighbour entry where there is none. One that's there
    /// already stays, ours or not. Every read looks again, which also settles
    /// a pin that got no answer.
    fn pin(&mut self, at: usize) {
        let mac = self.entries[at].mac;
        let pins = self.entries.iter().filter(|entry| entry.pinned).count();
        if !self.entries[at].pinned && pins >= MAX_PINS {
            return;
        }
        let free = self.firmware.unpinned(mac).unwrap_or_else(|error| {
            tracing::debug!("the neighbour entry for {mac}: {error}");
            false
        });
        if !free {
            return;
        }
        self.entries[at].pinned = true;
        let made = self.record()
            && self.firmware.pin(mac).unwrap_or_else(|error| {
                tracing::debug!("no neighbour entry for {mac}: {error}");
                !refused(&error)
            });
        if !made {
            self.entries[at].pinned = false;
            self.record();
        }
    }

    /// Registers a peer, and returns whether it may be registered now: only a
    /// refusal says it isn't, and without an answer the next read tells.
    fn register(&mut self, mac: MacAddr) -> bool {
        let Err(error) = self.firmware.set(wire::PEER_OP, &wire::peer_add(mac)) else {
            return true;
        };
        tracing::debug!("registering AWDL peer {mac}: {error}");
        let unknown = !refused(&error);
        self.resurvey |= unknown && !self.shared;
        unknown
    }

    /// Whether the firmware has room for one more, after dropping the peer of
    /// ours longest unheard when it's full: Apple devices change their
    /// address every few minutes and leave the old one behind.
    fn make_room(&mut self) -> bool {
        if self.has_room() {
            return true;
        }
        // One missed for longer is one that couldn't be removed just now.
        let quiet = REPLACEABLE..GONE;
        let ours = |entry: &Entry| entry.holder == Holder::Ours && quiet.contains(&entry.missed);
        let entries = self.entries.iter().enumerate();
        let oldest = entries
            .filter(|(_, entry)| ours(entry))
            .max_by_key(|(_, entry)| entry.missed)
            .map(|(at, _)| at);
        if let Some(at) = oldest {
            self.peer_down(at);
        }
        self.has_room()
    }

    fn has_room(&self) -> bool {
        let held = |entry: &&Entry| entry.holder != Holder::Nobody;
        self.entries.iter().filter(held).count() < wire::MAX_PEERS
    }

    /// Takes out what was put in here for a peer. What wouldn't go stays ours,
    /// and the peer counts as gone, so the next read tries again unless the
    /// peer is back by then. So does a pin of a dead session's on a radio that
    /// has been somebody else's since, which waits for one turned on here.
    fn peer_down(&mut self, at: usize) {
        let entry = &mut self.entries[at];
        if entry.pinned && !self.shared {
            if let Err(error) = self.firmware.unpin(entry.mac) {
                tracing::debug!("the neighbour entry for {} stays: {error}", entry.mac);
                entry.missed = GONE;
            } else {
                entry.pinned = false;
            }
        }
        if entry.holder == Holder::Ours {
            self.unregister(at);
        }
        self.record();
    }

    /// Removes a registration of ours. Until the owner's are known it could be
    /// theirs by now, so it waits for a read that says.
    fn unregister(&mut self, at: usize) {
        let entry = &mut self.entries[at];
        if self.surveyed || !self.shared {
            let del = wire::peer_del(entry.mac);
            let Err(error) = self.firmware.set(wire::PEER_OP, &del) else {
                entry.holder = Holder::Nobody;
                return;
            };
            tracing::debug!("AWDL peer {} stays registered: {error}", entry.mac);
            // The firmware can have dropped it already, which a read tells.
            self.resurvey = !self.shared;
        }
        entry.missed = GONE;
    }

    /// Has the firmware carry a receiver's service records, or none with
    /// empty `tlvs`. Firmware revisions take one of two forms, and one that
    /// takes neither leaves the receiver to its mDNS announcements. So does a
    /// shared radio, whose one payload is its owner's.
    pub(super) fn advertise(&mut self, tlvs: &[u8]) {
        // With none loaded a refusal stands, so it isn't sent again every few
        // seconds. While another is, or may be, every pass tries again.
        let there = self.loaded.0.as_deref() == Some(tlvs);
        let stands = self.asked == tlvs && !self.carried();
        tlvs.clone_into(&mut self.asked);
        if self.shared || there || stands {
            return;
        }
        let with_header = wire::with_header(tlvs);
        for headed in [self.loaded.1, !self.loaded.1] {
            let form = if headed { &with_header[..] } else { tlvs };
            let Err(error) = self.firmware.set(wire::SERVICE_PAYLOAD, form) else {
                self.loaded = (Some(tlvs.to_vec()), headed);
                return;
            };
            tracing::debug!("the AWDL service payload: {error}");
            if error.raw_os_error() == Some(libc::ENODEV) {
                // The interface is gone, and what it carried with it.
                self.loaded.0 = Some(Vec::new());
                return;
            }
            if !refused(&error) {
                if self.carried() {
                    self.loaded.0 = None;
                } else if !tlvs.is_empty() {
                    // Taking it out starts with the form that may be there.
                    self.loaded = (None, headed);
                }
            }
        }
    }

    /// Whether the firmware has a service payload of ours, or may have.
    fn carried(&self) -> bool {
        self.loaded.0.as_ref().is_none_or(|tlvs| !tlvs.is_empty())
    }

    /// Gives the firmware and the neighbour table back as they were.
    fn clear(&mut self) {
        self.entries.retain(Entry::undone);
        for _ in 0..CLEAR_TRIES {
            self.advertise(&[]);
            if self.record() && self.entries.is_empty() && !self.carried() {
                return;
            }
            self.survey();
            for at in 0..self.entries.len() {
                self.peer_down(at);
            }
            self.entries.retain(Entry::undone);
        }
        // There is no later read to try again on. The ledger keeps these for
        // the next session.
        for Entry { mac, .. } in &self.entries {
            tracing::warn!("what was set up for AWDL peer {mac} could not all be undone");
        }
        if self.carried() {
            tracing::warn!("the AWDL service payload could not be taken out");
        }
    }
}

impl<F: Firmware> Drop for Peers<F> {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
#[path = "peers_tests.rs"]
mod tests;
