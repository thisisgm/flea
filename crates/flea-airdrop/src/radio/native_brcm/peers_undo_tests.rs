//! Whose a registration and a neighbour entry are stays known through reads
//! cut short, an owner's changes and removals that fail.

use super::*;
use crate::radio::brcm::iovar::fake::operations;

#[test]
fn a_shared_table_cut_short_never_makes_its_owners_peer_ours() {
    let whole = operations(&[mac(1)]);
    let mut overrun = whole.clone();
    overrun[12..14].copy_from_slice(&3_u16.to_le_bytes());
    for cut in [whole[..whole.len() - 1].to_vec(), overrun] {
        let firmware = shared(&[1]);
        firmware.with(|state| state.peer_ops = vec![cut.clone(), cut]);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1, 2]);
        for _ in 0..2 {
            peers.poll().unwrap();
            assert!(firmware.with(|state| state.sets.is_empty()), "not known");
        }
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [mac(1), mac(2)]);
        quiet(&firmware, &mut peers);
        drop(peers);
        assert_eq!(registered(&firmware), [mac(1)]);
        let writes = firmware.with(|state| state.sets.clone());
        let ours = [
            wire::peer_add(mac(2)).to_vec(),
            wire::peer_del(mac(2)).to_vec(),
        ];
        assert_eq!(writes.len(), ours.len());
        assert!(writes.iter().map(|(_, data)| data).eq(&ours));
    }
}

#[test]
fn places_the_owner_frees_are_used_and_the_ones_still_held_are_kept() {
    let firmware = shared(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[1, 3, 9]);
    peers.poll().unwrap();
    let whole = operations(&registered(&firmware));
    // The owner is done with two, one of them still near.
    firmware.with(|state| {
        state
            .registered
            .retain(|held| ![mac(1), mac(2)].contains(held))
    });
    // A read that fails, or is cut short, says nothing of who is gone.
    firmware.with(|state| state.unreadable = vec![wire::PEER_OP]);
    peers.poll().unwrap();
    firmware.with(|state| state.unreadable.clear());
    for cut in [whole.len() - 1, 14, 2] {
        firmware.with(|state| state.peer_ops = vec![whole[..cut].to_vec()]);
        peers.poll().unwrap();
        let theirs = |entry: &&Entry| entry.holder == Holder::Theirs;
        assert_eq!(peers.entries.iter().filter(theirs).count(), 8, "{cut}");
        assert!(firmware.with(|state| state.sets.is_empty()));
    }
    peers.poll().unwrap();
    let theirs = [3, 4, 5, 6, 7, 8].map(mac);
    assert_eq!(registered(&firmware)[..6], theirs);
    assert_eq!(registered(&firmware)[6..], [mac(1), mac(9)]);
    drop(peers);
    assert_eq!(registered(&firmware), theirs);
    assert!(neighbours(&firmware).is_empty());
}

#[test]
fn a_peer_the_owner_registers_later_is_the_owners_too() {
    let firmware = shared(&[]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    peers.poll().unwrap();
    firmware.with(|state| state.registered = vec![mac(1)]);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    drop(peers);
    assert_eq!(registered(&firmware), [mac(1)]);
    assert!(firmware.with(|state| state.sets.is_empty()));
}

#[test]
fn a_registration_that_would_not_go_never_passes_for_the_owners() {
    for reads in [0, 1] {
        let firmware = shared(&[1]);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1, 2]);
        peers.poll().unwrap();
        firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
        quiet(&firmware, &mut peers);
        assert_eq!(registered(&firmware), [mac(1), mac(2)]);
        firmware.with(|state| state.unwritable.clear());
        for _ in 0..reads {
            peers.poll().unwrap();
            assert_eq!(registered(&firmware), [mac(1)]);
        }
        drop(peers);
        assert_eq!(registered(&firmware), [mac(1)]);
    }
    // The firmware can also have dropped it by itself.
    let firmware = shared(&[]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[2]);
    peers.poll().unwrap();
    firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
    quiet(&firmware, &mut peers);
    firmware.with(|state| state.registered.clear());
    peers.poll().unwrap();
    assert!(peers.entries.is_empty());
}

/// A radio turned on here, with a neighbour entry for 2 that was there before.
/// 1 and 3 are pinned here.
fn with_a_foreign_neighbour() -> (Fake, Peers<Fake>) {
    let firmware = shared(&[]);
    firmware.with(|state| state.neighbours = vec![mac(2)]);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1, 2, 3]);
    peers.poll().unwrap();
    assert_eq!(neighbours(&firmware), [mac(2), mac(1), mac(3)]);
    (firmware, peers)
}

#[test]
fn a_neighbour_that_would_not_go_is_taken_out_on_the_next_read_or_the_end() {
    for reads in [0, 1] {
        let (firmware, mut peers) = with_a_foreign_neighbour();
        firmware.with(|state| state.stuck = 2);
        quiet(&firmware, &mut peers);
        assert_eq!(neighbours(&firmware), [mac(2), mac(1), mac(3)]);
        assert!(registered(&firmware).is_empty(), "their places are free");
        for _ in 0..reads {
            peers.poll().unwrap();
            assert_eq!(neighbours(&firmware), [mac(2)]);
            assert!(peers.entries.is_empty());
        }
        drop(peers);
        assert_eq!(neighbours(&firmware), [mac(2)]);
        assert!(registered(&firmware).is_empty());
    }
}

#[test]
fn a_neighbour_that_would_not_go_is_still_ours_when_its_peer_returns() {
    let (firmware, mut peers) = with_a_foreign_neighbour();
    firmware.with(|state| state.stuck = 2);
    quiet(&firmware, &mut peers);
    near(&firmware, &[1, 2, 3]);
    peers.poll().unwrap();
    assert_eq!(neighbours(&firmware), [mac(2), mac(1), mac(3)]);
    assert_eq!(registered(&firmware), [mac(1), mac(2), mac(3)]);
    quiet(&firmware, &mut peers);
    assert_eq!(neighbours(&firmware), [mac(2)]);
    assert!(registered(&firmware).is_empty());
}

#[test]
fn the_end_tries_a_neighbour_again_but_not_for_ever() {
    let (firmware, peers) = with_a_foreign_neighbour();
    firmware.with(|state| state.stuck = 1);
    drop(peers);
    assert_eq!(neighbours(&firmware), [mac(2)]);
    assert!(registered(&firmware).is_empty());

    let (firmware, peers) = with_a_foreign_neighbour();
    firmware.with(|state| state.stuck = usize::MAX);
    drop(peers);
    let tries = usize::MAX - firmware.with(|state| state.stuck);
    assert_eq!(tries, 2 * CLEAR_TRIES as usize);
    assert!(registered(&firmware).is_empty(), "the rest is still undone");
}

#[test]
fn a_replaced_peers_neighbour_that_would_not_go_goes_on_the_next_read() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1, 2, 3, 4, 5, 6, 7, 8]);
    peers.poll().unwrap();
    near(&firmware, &[2, 3, 4, 5, 6, 7, 8, 9]);
    firmware.with(|state| state.stuck = 1);
    for _ in 0..REPLACEABLE {
        peers.poll().unwrap();
    }
    assert!(registered(&firmware).contains(&mac(9)));
    assert!(!registered(&firmware).contains(&mac(1)));
    assert!(neighbours(&firmware).contains(&mac(1)));
    peers.poll().unwrap();
    assert!(!neighbours(&firmware).contains(&mac(1)));
    assert_eq!(neighbours(&firmware).len(), 8);
}
