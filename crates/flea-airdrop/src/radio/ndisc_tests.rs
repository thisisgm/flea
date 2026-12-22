use super::*;
use crate::radio::netlink::Attrs;

const MAC: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 1]);
const OTHER: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 2]);
const NONE: u8 = 0x00;
const INCOMPLETE: u8 = 0x01;
const REACHABLE: u8 = 0x02;
const STALE: u8 = 0x04;
const FAILED: u8 = 0x20;

/// An entry as the kernel tells of it.
fn entry(mac: MacAddr, state: u8, router: bool) -> Vec<u8> {
    let mut entry = vec![0; NDMSG];
    entry[8..10].copy_from_slice(&u16::from(state).to_ne_bytes());
    entry[10] = if router { ROUTER } else { 0 };
    let mut a = Attrs::new();
    a.bytes(2, &mac.0);
    entry.extend_from_slice(&a.0);
    entry
}

/// The same where it maps to nothing: the kernel names no MAC, but still tells
/// whether it's a router's.
fn lost(state: u8, router: bool) -> Vec<u8> {
    let mut entry = entry(MAC, state, router);
    entry.truncate(NDMSG);
    entry
}

/// What is made of these changes, each by the kernel itself or by a program,
/// after an answer with this router flag.
fn heard(answered: bool, changes: &[(bool, Vec<u8>)]) -> Heard {
    let mut role = Role::new(answered);
    for (kernel, entry) in changes {
        match role.heard(*kernel, entry, MAC) {
            Heard::Theirs => {}
            settled => return settled,
        }
    }
    Heard::Theirs
}

#[test]
fn a_flag_the_answer_took_is_told_from_one_it_met() {
    for flag in [false, true] {
        let answer = (true, entry(MAC, STALE, flag));
        let theirs = (false, entry(MAC, REACHABLE, !flag));
        let taken = (true, entry(MAC, REACHABLE, flag));
        assert_eq!(heard(flag, std::slice::from_ref(&answer)), Heard::Answered);
        // Theirs came first, or by discovery, or right after the answer.
        assert_eq!(heard(flag, &[theirs.clone(), taken.clone()]), Heard::Taken);
        let discovered = (true, entry(MAC, STALE, !flag));
        assert_eq!(heard(flag, &[discovered, taken.clone()]), Heard::Taken);
        assert_eq!(heard(flag, &[answer, theirs.clone()]), Heard::Answered);
        // The answer hasn't come in, or changed nothing.
        let failed = (true, lost(FAILED, flag));
        assert_eq!(heard(flag, &[failed, theirs.clone()]), Heard::Theirs);
        // They took the flag back themselves, or have another MAC.
        let back = (false, entry(MAC, REACHABLE, flag));
        let checked = (true, entry(MAC, STALE, flag));
        assert_eq!(heard(flag, &[theirs, back, checked]), Heard::Answered);
        let elsewhere = (false, entry(OTHER, REACHABLE, !flag));
        assert_eq!(heard(flag, &[elsewhere, taken]), Heard::Answered);
    }
}

#[test]
fn a_flag_outlasts_the_mac_it_came_with() {
    for flag in [false, true] {
        let theirs = (false, entry(MAC, REACHABLE, !flag));
        let taken = (true, entry(MAC, STALE, flag));
        for state in [NONE, INCOMPLETE, FAILED] {
            for kernel in [false, true] {
                let failed = (kernel, lost(state, !flag));
                let changes = [theirs.clone(), failed.clone(), taken.clone()];
                assert_eq!(heard(flag, &changes), Heard::Taken);
                assert_eq!(heard(flag, &[failed, taken.clone()]), Heard::Taken);
                // Without the flag, there is none to give back.
                let cleared = (kernel, lost(state, flag));
                let changes = [theirs.clone(), cleared, taken.clone()];
                assert_eq!(heard(flag, &changes), Heard::Answered);
            }
        }
        // What the kernel tells of another MAC's entry isn't the answer, and
        // that entry's flag isn't one to give back.
        let elsewhere = (true, entry(OTHER, STALE, flag));
        assert_eq!(heard(flag, &[theirs, elsewhere.clone()]), Heard::Theirs);
        let failed = (false, lost(FAILED, !flag));
        let changes = [failed, elsewhere, taken];
        assert_eq!(heard(flag, &changes), Heard::Answered);
    }
}
