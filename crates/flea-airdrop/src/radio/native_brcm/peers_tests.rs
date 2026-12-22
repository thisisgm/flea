use super::*;
use crate::radio::brcm::iovar::fake::Fake;

#[path = "peers_crash_tests.rs"]
mod crash;
#[path = "peers_payload_tests.rs"]
mod payload;
#[path = "peers_reply_tests.rs"]
mod reply;
#[path = "peers_survey_tests.rs"]
mod survey;
#[path = "peers_undo_tests.rs"]
mod undo;

const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);

impl Peers<Fake> {
    /// The peers of the radio behind `firmware`, which has a run directory
    /// that lasts as long as it does.
    pub fn new(firmware: Fake, own: MacAddr, activated: bool) -> Self {
        let ledger = Ledger::open(&firmware.run(), INDEX).unwrap();
        Peers::restore(firmware, own, activated, ledger)
    }
}

const INDEX: u32 = 9;

fn mac(last: u8) -> MacAddr {
    MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, last])
}

fn near(firmware: &Fake, macs: &[u8]) {
    firmware.with(|state| state.nearby = macs.iter().map(|last| (mac(*last), -50)).collect());
}

fn registered(firmware: &Fake) -> Vec<MacAddr> {
    firmware.with(|state| state.registered.clone())
}

/// The neighbour entries that stay until somebody takes them out.
fn neighbours(firmware: &Fake) -> Vec<MacAddr> {
    firmware.with(|state| state.neighbours.clone())
}

/// Every peer with a neighbour entry, the ones the kernel drops by itself last.
fn reachable(firmware: &Fake) -> Vec<MacAddr> {
    firmware.with(|state| [&state.neighbours[..], &state.offered].concat())
}

/// A radio that was running, with these peers registered by its owner.
fn shared(registered: &[u8]) -> Fake {
    let firmware = Fake::default();
    firmware.with(|state| state.registered = registered.iter().copied().map(mac).collect());
    firmware
}

/// Everyone leaves, and stays away long enough to be forgotten.
fn quiet(firmware: &Fake, peers: &mut Peers<Fake>) {
    near(firmware, &[]);
    for _ in 0..GONE {
        peers.poll().unwrap();
    }
}

#[test]
fn a_heard_peer_is_registered_and_pinned_once_and_both_go_on_teardown() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1, 2]);
    let found = peers.poll().unwrap();
    assert_eq!(found[0].mac, mac(1));
    assert_eq!(found[0].rssi, Some(-50));
    assert_eq!(registered(&firmware), [mac(1), mac(2)]);
    assert_eq!(neighbours(&firmware), [mac(1), mac(2)]);
    let writes = firmware.with(|state| state.sets.clone());
    assert_eq!(
        writes[0],
        (wire::PEER_OP.into(), wire::peer_add(mac(1)).to_vec())
    );
    peers.poll().unwrap();
    assert_eq!(firmware.with(|state| state.sets.len()), 2, "added once");
    drop(peers);
    assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
}

#[test]
fn dropping_the_registry_tears_it_down() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    drop(peers);
    assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
}

#[test]
fn a_peer_goes_after_thirty_seconds_unheard_and_a_failed_read_ages_nobody() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    firmware.with(|state| state.broken = vec![wire::ADVERTISERS]);
    for _ in 0..2 * GONE {
        assert!(peers.poll().is_err());
    }
    firmware.with(|state| state.broken.clear());
    near(&firmware, &[]);
    for _ in 1..GONE {
        assert!(peers.poll().unwrap().is_empty());
        assert_eq!(registered(&firmware), [mac(1)]);
    }
    peers.poll().unwrap();
    assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
}

#[test]
fn a_link_brought_up_here_starts_with_an_empty_peer_table() {
    let firmware = Fake::default();
    firmware.with(|state| state.registered = vec![mac(8), mac(9)]);
    let _peers = Peers::new(firmware.clone(), OWN, true);
    assert!(registered(&firmware).is_empty());
}

#[test]
fn a_link_that_was_up_keeps_its_owners_peers_and_neighbours() {
    // The owner's peer comes with a neighbour entry of its own, or without.
    for theirs in [vec![], vec![mac(9)]] {
        for expires in [false, true] {
            let firmware = shared(&[9]);
            firmware.with(|state| state.neighbours.clone_from(&theirs));
            let mut peers = Peers::new(firmware.clone(), OWN, false);
            near(&firmware, &[9, 1]);
            peers.poll().unwrap();
            // It is not added again, but can be reached.
            assert_eq!(registered(&firmware), [mac(9), mac(1)]);
            assert_eq!(firmware.with(|state| state.sets.len()), 1);
            assert_eq!(reachable(&firmware), [mac(9), mac(1)]);
            if expires {
                quiet(&firmware, &mut peers);
                assert_eq!(registered(&firmware), [mac(9)]);
                assert_eq!(neighbours(&firmware), theirs);
                // The kernel has dropped what it was offered by then.
                firmware.with(|state| state.offered.clear());
                near(&firmware, &[9]);
                peers.poll().unwrap();
                assert_eq!(reachable(&firmware), [mac(9)], "back in reach");
            }
            drop(peers);
            assert_eq!(registered(&firmware), [mac(9)]);
            assert_eq!(neighbours(&firmware), theirs);
        }
    }
}

#[test]
fn a_neighbour_that_was_there_stays_whoever_registers_its_peer() {
    for activated in [false, true] {
        let firmware = shared(&[]);
        firmware.with(|state| state.neighbours = vec![mac(1)]);
        let mut peers = Peers::new(firmware.clone(), OWN, activated);
        near(&firmware, &[1, 2]);
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [mac(1), mac(2)]);
        assert_eq!(reachable(&firmware), [mac(1), mac(2)]);
        quiet(&firmware, &mut peers);
        assert!(registered(&firmware).is_empty());
        assert_eq!(neighbours(&firmware), [mac(1)]);
        drop(peers);
        assert_eq!(neighbours(&firmware), [mac(1)]);
    }
}

#[test]
fn a_full_table_never_gives_away_its_owners_places() {
    let firmware = shared(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let theirs = registered(&firmware);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[2, 3, 4, 5, 6, 7, 8, 9]);
    for _ in 0..2 * GONE {
        assert_eq!(peers.poll().unwrap().len(), 8, "the ninth is still seen");
    }
    assert!(reachable(&firmware).contains(&mac(9)));
    drop(peers);
    assert_eq!(registered(&firmware), theirs);
    assert!(firmware.with(|state| state.sets.is_empty()));
    assert!(neighbours(&firmware).is_empty());
}

#[test]
fn a_peer_nobody_registered_leaves_no_neighbour_on_a_shared_link() {
    // The firmware refuses it, or the owner's eight leave it no place.
    for theirs in [&[][..], &[11, 12, 13, 14, 15, 16, 17, 18]] {
        for expires in [false, true] {
            let firmware = shared(theirs);
            let mut peers = Peers::new(firmware.clone(), OWN, false);
            if theirs.is_empty() {
                firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
            }
            near(&firmware, &[1]);
            peers.poll().unwrap();
            assert!(!registered(&firmware).contains(&mac(1)));
            assert_eq!(reachable(&firmware), [mac(1)]);
            if expires {
                quiet(&firmware, &mut peers);
                assert!(neighbours(&firmware).is_empty());
            }
            drop(peers);
            assert!(neighbours(&firmware).is_empty());
            assert_eq!(registered(&firmware).len(), theirs.len());
        }
    }
}

#[test]
fn a_shared_table_that_will_not_read_is_not_an_empty_one() {
    let firmware = shared(&[1, 2]);
    firmware.with(|state| state.unreadable = vec![wire::PEER_OP]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[1, 3]);
    for _ in 0..REPLACEABLE {
        peers.poll().unwrap();
    }
    assert!(firmware.with(|state| state.sets.is_empty()));
    assert_eq!(reachable(&firmware), [mac(1), mac(3)]);
    // Once it reads, what it holds is the owner's and the rest is free.
    firmware.with(|state| state.unreadable.clear());
    peers.poll().unwrap();
    assert_eq!(registered(&firmware), [mac(1), mac(2), mac(3)]);
    drop(peers);
    assert_eq!(registered(&firmware), [mac(1), mac(2)]);
    assert!(neighbours(&firmware).is_empty());
}

#[test]
fn a_full_firmware_table_gives_a_new_peer_the_place_of_one_gone_quiet() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1, 2, 3, 4, 5, 6, 7, 8]);
    peers.poll().unwrap();
    near(&firmware, &[2, 3, 4, 5, 6, 7, 8, 9]);
    for _ in 1..REPLACEABLE {
        peers.poll().unwrap();
        assert!(!registered(&firmware).contains(&mac(9)));
    }
    // It can still be seen, and has its neighbour entry, while it waits.
    assert!(neighbours(&firmware).contains(&mac(9)));
    peers.poll().unwrap();
    assert!(registered(&firmware).contains(&mac(9)));
    assert!(!registered(&firmware).contains(&mac(1)));
    assert_eq!(registered(&firmware).len(), wire::MAX_PEERS);
}

#[test]
fn a_refused_peer_is_listed_and_tried_again() {
    let firmware = Fake::default();
    firmware.with(|state| state.broken = vec![wire::PEER_OP]);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    assert_eq!(peers.poll().unwrap().len(), 1);
    assert!(registered(&firmware).is_empty());
    assert_eq!(neighbours(&firmware), [mac(1)]);
    firmware.with(|state| state.broken.clear());
    peers.poll().unwrap();
    assert_eq!(registered(&firmware), [mac(1)]);
}
