//! What a read of the firmware's own table settles, and what waits for a whole
//! one: whose a registration is, what goes at the start, and what is removed.

use super::*;
use crate::radio::brcm::iovar::fake::operations;

/// The peers `awdl_peer_op` was asked to add (`true`) or remove, in order.
fn asked(firmware: &Fake) -> Vec<(bool, MacAddr)> {
    let sets = firmware.with(|state| state.sets.clone());
    let ops = sets.iter().filter(|(name, _)| name == wire::PEER_OP);
    ops.map(|(_, op)| (op[1] == 0, MacAddr(op[2..8].try_into().unwrap())))
        .collect()
}

#[test]
fn a_registration_that_vanished_is_no_longer_ours_to_remove() {
    // The owner takes the peer over with a read in between, or just before
    // the end.
    for reads in [0, 1, 2 * GONE] {
        let firmware = shared(&[]);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1]);
        peers.poll().unwrap();
        firmware.with(|state| state.registered.clear());
        near(&firmware, &[]);
        peers.poll().unwrap();
        firmware.with(|state| state.registered = vec![mac(1)]);
        for _ in 0..reads {
            peers.poll().unwrap();
        }
        drop(peers);
        assert_eq!(registered(&firmware), [mac(1)], "after {reads} reads");
        assert_eq!(asked(&firmware), [(true, mac(1))]);
    }
}

#[test]
fn a_registration_that_vanished_under_a_near_peer_is_made_again() {
    let firmware = shared(&[11, 12, 13, 14, 15, 16, 17]);
    let theirs = registered(&firmware);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    firmware.with(|state| state.registered.retain(|held| *held != mac(1)));
    peers.poll().unwrap();
    assert!(
        registered(&firmware).contains(&mac(1)),
        "one place, its own"
    );
    assert_eq!(asked(&firmware), [(true, mac(1)), (true, mac(1))]);
    assert_eq!(reachable(&firmware), [mac(1)]);
    drop(peers);
    assert_eq!(registered(&firmware), theirs);
}

#[test]
fn a_radio_turned_on_here_is_cleaned_up_and_used_only_from_a_whole_read() {
    let whole = operations(&[mac(1), mac(2)]);
    for unreadable in [vec![], vec![wire::PEER_OP]] {
        let firmware = shared(&[1, 2]);
        firmware.with(|state| {
            state.peer_ops = vec![whole[..14].to_vec(); 2];
            state.unreadable.clone_from(&unreadable);
        });
        let mut peers = Peers::new(firmware.clone(), OWN, true);
        near(&firmware, &[3]);
        assert_eq!(peers.poll().unwrap().len(), 1, "it is still seen");
        assert!(asked(&firmware).is_empty(), "{:?}", asked(&firmware));
        assert_eq!(neighbours(&firmware), [mac(3)]);
        firmware.with(|state| {
            state.unreadable.clear();
            state.peer_ops.clear();
        });
        peers.poll().unwrap();
        let cleaned = [(false, mac(1)), (false, mac(2)), (true, mac(3))];
        assert_eq!(asked(&firmware), cleaned);
        // Nobody else registers there, so once is enough.
        let gets = firmware.with(|state| state.gets);
        peers.poll().unwrap();
        assert_eq!(firmware.with(|state| state.gets), gets + 1);
        drop(peers);
        assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
    }
}

#[test]
fn an_empty_table_is_a_whole_one() {
    let firmware = Fake::default();
    firmware.with(|state| state.peer_ops = vec![vec![0, 0]]);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    assert_eq!(asked(&firmware), [(true, mac(1))]);
    assert_eq!(
        firmware.with(|state| state.gets),
        2,
        "read once, then who's near"
    );
}

#[test]
fn a_dead_sessions_registration_that_would_not_go_fills_its_place_until_it_does() {
    let firmware = shared(&[1, 2, 3, 4, 5, 6, 7, 8]);
    firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[8, 9]);
    peers.poll().unwrap();
    assert!(
        !asked(&firmware).contains(&(true, mac(9))),
        "there is no room"
    );
    firmware.with(|state| state.unwritable.clear());
    peers.poll().unwrap();
    assert_eq!(registered(&firmware), [mac(8), mac(9)]);
    drop(peers);
    assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
}

#[test]
fn a_removal_on_a_shared_radio_waits_until_the_owners_peers_are_known() {
    let cut = operations(&[mac(1), mac(2)])[..14].to_vec();
    for unreadable in [vec![], vec![wire::PEER_OP]] {
        for taken_over in [false, true] {
            let firmware = shared(&[]);
            let mut peers = Peers::new(firmware.clone(), OWN, false);
            near(&firmware, &[1]);
            peers.poll().unwrap();
            near(&firmware, &[]);
            for _ in 1..GONE {
                peers.poll().unwrap();
            }
            firmware.with(|state| {
                state.peer_ops = vec![cut.clone(); 2];
                state.unreadable.clone_from(&unreadable);
            });
            for _ in 0..2 {
                peers.poll().unwrap();
                assert_eq!(asked(&firmware), [(true, mac(1))], "not known");
            }
            firmware.with(|state| {
                state.unreadable.clear();
                state.peer_ops.clear();
            });
            if taken_over {
                firmware.with(|state| state.registered.clear());
                peers.poll().unwrap();
                firmware.with(|state| state.registered = vec![mac(1)]);
            }
            peers.poll().unwrap();
            assert_eq!(registered(&firmware).is_empty(), !taken_over);
            drop(peers);
            assert_eq!(registered(&firmware).is_empty(), !taken_over);
        }
    }
}

#[test]
fn the_end_on_a_shared_radio_removes_nothing_it_cannot_tell_is_ours() {
    // One read that is cut short is tried again; none that works leaves it.
    let cut = operations(&[mac(1), mac(2)])[..14].to_vec();
    for (cuts, left) in [(1, 0), (CLEAR_TRIES as usize, 1)] {
        let firmware = shared(&[]);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1]);
        peers.poll().unwrap();
        firmware.with(|state| state.peer_ops = vec![cut.clone(); cuts]);
        drop(peers);
        assert_eq!(registered(&firmware).len(), left);
    }
}

#[test]
fn a_removal_that_failed_is_tried_again_and_its_place_goes_to_the_next_peer() {
    for activated in [false, true] {
        let firmware = shared(&[]);
        let mut peers = Peers::new(firmware.clone(), OWN, activated);
        near(&firmware, &[1, 2, 3, 4, 5, 6, 7, 8]);
        peers.poll().unwrap();
        near(&firmware, &[2, 3, 4, 5, 6, 7, 8, 9]);
        for _ in 1..REPLACEABLE {
            peers.poll().unwrap();
        }
        firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
        peers.poll().unwrap();
        assert_eq!(asked(&firmware).last(), Some(&(false, mac(1))));
        assert!(registered(&firmware).contains(&mac(1)));
        firmware.with(|state| state.unwritable.clear());
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [2, 3, 4, 5, 6, 7, 8, 9].map(mac));
        drop(peers);
        assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
    }
}

#[test]
fn the_end_tries_a_failed_removal_again_on_a_radio_turned_on_here() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
    quiet(&firmware, &mut peers);
    assert_eq!(registered(&firmware), [mac(1)]);
    firmware.with(|state| state.unwritable.clear());
    drop(peers);
    assert!(registered(&firmware).is_empty());
}

#[test]
fn a_removal_that_keeps_failing_holds_only_its_own_place() {
    // The table can be read again meanwhile, or not.
    for unreadable in [vec![], vec![wire::PEER_OP]] {
        let firmware = Fake::default();
        let mut peers = Peers::new(firmware.clone(), OWN, true);
        near(&firmware, &[1]);
        peers.poll().unwrap();
        near(&firmware, &[]);
        for _ in 1..GONE {
            peers.poll().unwrap();
        }
        firmware.with(|state| {
            state.kept = vec![mac(1)];
            state.unreadable.clone_from(&unreadable);
        });
        near(&firmware, &[2]);
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [mac(1), mac(2)]);
        // It still counts, so of eight peers only seven have a place.
        near(&firmware, &[2, 3, 4, 5, 6, 7, 8, 9]);
        let tries = |firmware: &Fake| {
            let asked = asked(firmware);
            asked.iter().filter(|op| **op == (false, mac(1))).count()
        };
        for _ in 0..3 {
            let before = tries(&firmware);
            peers.poll().unwrap();
            assert_eq!(tries(&firmware), before + 1, "tried again on every read");
            assert_eq!(registered(&firmware), [1, 2, 3, 4, 5, 6, 7, 8].map(mac));
            assert!(!asked(&firmware).contains(&(true, mac(9))));
        }
        firmware.with(|state| state.kept.clear());
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [2, 3, 4, 5, 6, 7, 8, 9].map(mac));
        drop(peers);
        assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
    }
}

#[test]
fn an_owners_changing_peers_do_not_pile_up_while_nobody_can_be_heard() {
    for heard in [false, true] {
        let firmware = shared(&[]);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        if heard {
            near(&firmware, &[200]);
            peers.poll().unwrap();
        }
        firmware.with(|state| state.unreadable = vec![wire::ADVERTISERS]);
        for last in 1..=100 {
            firmware.with(|state| state.registered = vec![mac(last)]);
            assert!(peers.poll().is_err());
        }
        assert_eq!(peers.entries.len(), 1);
        assert!(peers.entries.iter().all(|entry| entry.missed == 0));
        drop(peers);
        assert_eq!(registered(&firmware), [mac(100)]);
    }
}

#[test]
fn a_removal_refused_because_it_was_gone_already_frees_its_place() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    firmware.with(|state| {
        state.registered.clear();
        state.unwritable = vec![wire::PEER_OP];
    });
    quiet(&firmware, &mut peers);
    peers.poll().unwrap();
    assert!(peers.entries.is_empty(), "{:?}", peers.entries);
}

#[test]
fn a_shared_radios_service_payload_is_never_touched() {
    for activated in [false, true] {
        let firmware = Fake::default();
        let mut peers = Peers::new(firmware.clone(), OWN, activated);
        peers.advertise(&[2, 1, 0, 9]);
        peers.advertise(&[]);
        peers.advertise(&[2, 1, 0, 7]);
        drop(peers);
        let sets = firmware.with(|state| state.sets.clone());
        let loaded: Vec<_> = sets.iter().map(|(_, data)| &data[..]).collect();
        let ours: [&[u8]; 4] = [&[2, 1, 0, 9], &[], &[2, 1, 0, 7], &[]];
        assert!(sets.iter().all(|(name, _)| name == wire::SERVICE_PAYLOAD));
        assert_eq!(loaded, if activated { &ours[..] } else { &[] });
    }
}

#[test]
fn neighbours_that_will_not_go_stop_new_ones_until_they_do() {
    let firmware = Fake::default();
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    firmware.with(|state| state.stuck = usize::MAX);
    // Sixteen new addresses on every read, as if none lasted.
    for round in 0..12 {
        let addresses: Vec<u8> = (1..=16).map(|last| round * 16 + last).collect();
        near(&firmware, &addresses);
        peers.poll().unwrap();
        assert!(neighbours(&firmware).len() <= MAX_PINS);
    }
    quiet(&firmware, &mut peers);
    assert_eq!(neighbours(&firmware).len(), MAX_PINS);
    assert_eq!(peers.entries.len(), MAX_PINS, "and the rest are forgotten");
    near(&firmware, &[200]);
    peers.poll().unwrap();
    assert!(!neighbours(&firmware).contains(&mac(200)));
    assert_eq!(registered(&firmware), [mac(200)], "that needs no pin");
    // The ones already made are still ours to take out.
    firmware.with(|state| state.stuck = 0);
    peers.poll().unwrap();
    assert_eq!(neighbours(&firmware), [mac(200)]);
    drop(peers);
    assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
}
