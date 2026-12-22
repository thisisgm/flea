//! Peers the radio hears but no mDNS names. A Mac open to everyone may
//! announce nothing until it's asked, so each is asked with a `/Discover`
//! at the address its MAC gives.

use std::collections::HashMap;
use std::net::SocketAddrV6;
use std::time::Duration;

use tokio::time::Instant;

use crate::awdl::MacAddr;
use crate::cli::radio::PORT;

/// Between asking a peer that didn't answer, or isn't to be listed.
const RETRY: Duration = Duration::from_secs(5);

/// Where the peer with this MAC answers, if it isn't us.
pub(super) fn target(local: SocketAddrV6, mac: MacAddr) -> Option<SocketAddrV6> {
    let address = mac.link_local();
    (address != *local.ip()).then(|| SocketAddrV6::new(address, PORT, 0, local.scope_id()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Asking,
    Listed,
    RetryAt(Instant),
}

/// What is known of each peer in the radio's table.
#[derive(Debug, Default)]
pub(super) struct Direct {
    peers: HashMap<MacAddr, State>,
}

impl Direct {
    /// The peers to ask now, at most `room` of those `near`, which count as
    /// being asked from here on. One that has left is forgotten once nothing
    /// is out to it, and asked again if it comes back.
    pub(super) fn due(&mut self, near: &[MacAddr], now: Instant, room: usize) -> Vec<MacAddr> {
        self.peers
            .retain(|mac, state| *state == State::Asking || near.contains(mac));
        let mut due = Vec::new();
        for mac in near {
            let ready = match self.peers.get(mac) {
                None => true,
                Some(State::RetryAt(at)) => now >= *at,
                Some(State::Asking | State::Listed) => false,
            };
            if ready && due.len() < room {
                self.peers.insert(*mac, State::Asking);
                due.push(*mac);
            }
        }
        due
    }

    /// A probe is out to the peer, for what mDNS said of it.
    pub(super) fn asking(&mut self, mac: MacAddr) {
        self.peers.insert(mac, State::Asking);
    }

    /// The peer answered, here or through mDNS.
    pub(super) fn listed(&mut self, mac: MacAddr) {
        self.peers.insert(mac, State::Listed);
    }

    #[cfg(test)]
    pub(super) fn known(&self) -> usize {
        self.peers.len()
    }

    pub(super) fn unanswered(&mut self, mac: MacAddr, now: Instant) {
        self.peers.insert(mac, State::RetryAt(now + RETRY));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac(last: u8) -> MacAddr {
        MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, last])
    }

    #[test]
    fn a_macs_address_carries_our_scope_and_is_never_our_own() {
        let peer: MacAddr = "86:08:04:8a:2b:f4".parse().unwrap();
        let local: SocketAddrV6 = "[fe80::1%7]:8770".parse().unwrap();
        let there = target(local, peer).unwrap();
        assert_eq!(there.to_string(), "[fe80::8408:4ff:fe8a:2bf4%7]:8770");
        assert!(target(there, peer).is_none());
    }

    #[test]
    fn a_silent_peer_is_asked_again_after_a_pause_and_a_listed_one_is_not() {
        let mut direct = Direct::default();
        let start = Instant::now();
        let near = [mac(1), mac(2)];
        assert_eq!(direct.due(&near, start, 8), near);
        assert!(direct.due(&near, start, 8).is_empty(), "both are out");
        direct.listed(mac(1));
        direct.unanswered(mac(2), start);
        assert!(direct.due(&near, start + RETRY / 2, 8).is_empty());
        assert_eq!(direct.due(&near, start + RETRY, 8), [mac(2)]);
    }

    #[test]
    fn a_peer_mdns_found_is_not_asked() {
        let mut direct = Direct::default();
        direct.asking(mac(1));
        assert!(direct.due(&[mac(1)], Instant::now(), 8).is_empty());
        direct.listed(mac(1));
        assert!(direct.due(&[mac(1)], Instant::now(), 8).is_empty());
    }

    #[test]
    fn a_peer_that_left_is_asked_when_it_returns_and_nothing_is_out_to_it() {
        let mut direct = Direct::default();
        let now = Instant::now();
        direct.due(&[mac(1)], now, 8);
        assert!(direct.due(&[], now, 8).is_empty());
        assert!(direct.due(&[mac(1)], now, 8).is_empty(), "still out");
        direct.listed(mac(1));
        assert!(direct.due(&[], now, 8).is_empty());
        assert!(direct.peers.is_empty());
        assert_eq!(direct.due(&[mac(1)], now, 8), [mac(1)]);
    }

    #[test]
    fn a_crowd_is_asked_as_there_is_room() {
        let mut direct = Direct::default();
        let now = Instant::now();
        let near: Vec<_> = (0..12).map(mac).collect();
        assert_eq!(direct.due(&near, now, 8), near[..8]);
        assert!(direct.due(&near, now, 0).is_empty());
        direct.unanswered(near[0], now);
        assert_eq!(direct.due(&near, now, 1), near[8..9]);
    }
}
