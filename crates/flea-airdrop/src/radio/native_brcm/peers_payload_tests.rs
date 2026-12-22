//! The one service payload the firmware carries: what it refuses isn't sent
//! for ever, and what it took is taken out again.

use super::*;

const FIRST: [u8; 4] = [2, 1, 0, 9];
const SECOND: [u8; 4] = [2, 1, 0, 10];

/// Every payload written, refused ones too.
fn payloads(firmware: &Fake) -> Vec<Vec<u8>> {
    firmware.with(|state| state.sets.iter().map(|(_, data)| data.clone()).collect())
}

fn refuse(firmware: &Fake, refused: bool) {
    let names = if refused {
        vec![wire::SERVICE_PAYLOAD]
    } else {
        Vec::new()
    };
    firmware.with(|state| state.unwritable = names);
}

/// A radio turned on here that took `FIRST` and now refuses payloads.
fn loaded_then_refusing(wants_header: bool) -> (Fake, Peers<Fake>) {
    let firmware = Fake::default();
    firmware.with(|state| state.wants_header = wants_header);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    peers.advertise(&FIRST);
    refuse(&firmware, true);
    firmware.with(|state| state.sets.clear());
    (firmware, peers)
}

#[test]
fn the_service_payload_loads_once_in_the_form_the_firmware_takes() {
    let bare = Fake::default();
    let mut peers = Peers::new(bare.clone(), OWN, true);
    peers.advertise(&[2, 1, 0, 9]);
    peers.advertise(&[2, 1, 0, 9]);
    assert_eq!(payloads(&bare), [vec![2, 1, 0, 9]]);
    drop(peers);
    assert_eq!(payloads(&bare).last(), Some(&vec![]), "and goes again");

    let headed = Fake::default();
    headed.with(|state| state.wants_header = true);
    let mut peers = Peers::new(headed.clone(), OWN, true);
    peers.advertise(&[2, 1, 0, 9]);
    assert_eq!(payloads(&headed)[1], [4, 0, 8, 0, 2, 1, 0, 9]);
    peers.advertise(&[2, 1, 0, 7]);
    assert_eq!(payloads(&headed).len(), 3, "the form is remembered");

    let neither = Fake::default();
    neither.with(|state| state.broken = vec![wire::SERVICE_PAYLOAD]);
    let mut peers = Peers::new(neither.clone(), OWN, true);
    peers.advertise(&[2, 1, 0, 9]);
    peers.advertise(&[2, 1, 0, 9]);
    assert_eq!(payloads(&neither).len(), 2, "a refusal is not repeated");
}

#[test]
fn a_withdrawal_that_failed_is_tried_again_until_it_works() {
    for (wants_header, none) in [(false, vec![]), (true, vec![4, 0, 4, 0])] {
        let (firmware, mut peers) = loaded_then_refusing(wants_header);
        for passes in 1..=2 {
            peers.advertise(&[]);
            assert_eq!(payloads(&firmware).len(), 2 * passes, "both forms");
        }
        refuse(&firmware, false);
        peers.advertise(&[]);
        assert_eq!(payloads(&firmware).len(), 5);
        assert_eq!(payloads(&firmware)[4], none, "in the form it took");
        peers.advertise(&[]);
        drop(peers);
        assert_eq!(payloads(&firmware).len(), 5, "it is out");
    }
}

#[test]
fn a_replacement_that_failed_leaves_the_older_payload_ours_to_take_out() {
    let (firmware, mut peers) = loaded_then_refusing(false);
    peers.advertise(&SECOND);
    refuse(&firmware, false);
    peers.advertise(&[]);
    assert_eq!(payloads(&firmware).len(), 3);
    assert!(payloads(&firmware)[2].is_empty());

    // The withdrawal can fail too, and the end is then what takes it out.
    let (firmware, mut peers) = loaded_then_refusing(false);
    peers.advertise(&SECOND);
    peers.advertise(&[]);
    refuse(&firmware, false);
    drop(peers);
    assert_eq!(payloads(&firmware).len(), 5);
    assert!(payloads(&firmware)[4].is_empty());

    // While it is still wanted the replacement goes in as soon as it can.
    let (firmware, mut peers) = loaded_then_refusing(false);
    peers.advertise(&SECOND);
    refuse(&firmware, false);
    peers.advertise(&SECOND);
    peers.advertise(&SECOND);
    assert_eq!(payloads(&firmware).len(), 3);
    assert_eq!(payloads(&firmware)[2], SECOND);
}

#[test]
fn the_end_takes_the_payload_out_but_does_not_try_for_ever() {
    let (firmware, mut peers) = loaded_then_refusing(false);
    peers.advertise(&[]);
    refuse(&firmware, false);
    drop(peers);
    assert_eq!(payloads(&firmware).len(), 3);
    assert!(payloads(&firmware)[2].is_empty());

    let (firmware, peers) = loaded_then_refusing(false);
    drop(peers);
    let tries = 2 * CLEAR_TRIES as usize;
    assert_eq!(payloads(&firmware).len(), tries);
}

#[test]
fn a_payload_refused_is_not_sent_again_nor_withdrawn() {
    for code in [libc::EOPNOTSUPP, libc::EPERM, libc::EBADE] {
        let firmware = Fake::default();
        refuse(&firmware, true);
        firmware.with(|state| state.refusal = Some(code));
        let mut peers = Peers::new(firmware.clone(), OWN, true);
        for _ in 0..3 {
            peers.advertise(&FIRST);
        }
        assert_eq!(payloads(&firmware).len(), 2, "both forms, {code}");
        for _ in 0..3 {
            peers.advertise(&[]);
        }
        drop(peers);
        assert_eq!(payloads(&firmware).len(), 2, "none is there, {code}");
    }
}

/// Has the firmware lose the answer to every payload it takes, or none.
fn lose(firmware: &Fake, code: Option<i32>) {
    firmware.with(|state| state.lost = code.map(|code| (wire::SERVICE_PAYLOAD, code)));
}

fn carried(firmware: &Fake) -> Vec<u8> {
    firmware.with(|state| state.payload.clone())
}

/// Each form as `wants_header`, `FIRST` in it and none in it, with each error
/// that leaves open whether the firmware took what it was sent.
fn lost_answers() -> impl Iterator<Item = (bool, Vec<u8>, Vec<u8>, i32)> {
    let codes = [libc::EIO, libc::ETIMEDOUT, libc::EINVAL];
    codes.into_iter().flat_map(|code| {
        let [first, none] = [&FIRST[..], &[]].map(wire::with_header);
        let bare = (false, FIRST.to_vec(), Vec::new(), code);
        [bare, (true, first, none, code)]
    })
}

/// A radio turned on here that took `FIRST` and lost the answer.
fn taken_unanswered(wants_header: bool, code: i32) -> (Fake, Peers<Fake>) {
    let firmware = Fake::default();
    firmware.with(|state| state.wants_header = wants_header);
    lose(&firmware, Some(code));
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    peers.advertise(&FIRST);
    lose(&firmware, None);
    (firmware, peers)
}

#[test]
fn a_payload_taken_without_an_answer_is_withdrawn_until_it_is_out() {
    for (wants_header, first, none, code) in lost_answers() {
        for at_the_end in [false, true] {
            let (firmware, mut peers) = taken_unanswered(wants_header, code);
            assert_eq!(carried(&firmware), first);
            refuse(&firmware, true);
            peers.advertise(&[]);
            assert_eq!(carried(&firmware), first, "that one failed");
            refuse(&firmware, false);
            firmware.with(|state| state.sets.clear());
            if !at_the_end {
                peers.advertise(&[]);
                assert_eq!(carried(&firmware), none, "{code}");
                peers.advertise(&[]);
            }
            drop(peers);
            assert_eq!(carried(&firmware), none, "{code}");
            let once = std::slice::from_ref(&none);
            assert_eq!(payloads(&firmware), once, "in its form");
        }
    }
}

#[test]
fn a_payload_without_an_answer_is_sent_again_until_it_has_one() {
    for (wants_header, first, _, code) in lost_answers() {
        let (firmware, mut peers) = taken_unanswered(wants_header, code);
        // A refusal now says nothing about the one before it.
        refuse(&firmware, true);
        for passes in 1..=2 {
            firmware.with(|state| state.sets.clear());
            peers.advertise(&FIRST);
            assert_eq!(payloads(&firmware).len(), 2, "pass {passes}");
        }
        refuse(&firmware, false);
        firmware.with(|state| state.sets.clear());
        peers.advertise(&FIRST);
        peers.advertise(&FIRST);
        assert_eq!(payloads(&firmware), [first], "{code}");
    }
}

#[test]
fn a_change_without_an_answer_leaves_what_was_loaded_unknown() {
    for (wants_header, first, none, code) in lost_answers() {
        for change in [&SECOND[..], &[]] {
            let (firmware, mut peers) = loaded_then_refusing(wants_header);
            refuse(&firmware, false);
            lose(&firmware, Some(code));
            peers.advertise(change);
            assert_ne!(carried(&firmware), first);
            // Wanted again, it is not taken for the one still there.
            lose(&firmware, None);
            refuse(&firmware, true);
            peers.advertise(&FIRST);
            refuse(&firmware, false);
            peers.advertise(&FIRST);
            assert_eq!(carried(&firmware), first, "{code}");
            drop(peers);
            assert_eq!(carried(&firmware), none, "{code}");
        }
    }
}

#[test]
fn an_interface_that_is_gone_carries_nothing_to_withdraw() {
    let (firmware, mut peers) = loaded_then_refusing(false);
    firmware.with(|state| state.refusal = Some(libc::ENODEV));
    peers.advertise(&[]);
    peers.advertise(&[]);
    drop(peers);
    assert_eq!(payloads(&firmware).len(), 1);
}
