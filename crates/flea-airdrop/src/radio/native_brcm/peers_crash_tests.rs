//! A process killed on a radio that stays up: the next one takes out what it
//! put there, and nothing else.

use std::mem::ManuallyDrop;

use super::*;
use crate::radio::brcm::iovar::fake::operations;
use crate::radio::journal::{Journal, Step};
use crate::radio::native_brcm::ledger::reclaim;
use crate::radio::native_brcm::started_awdl;

const FILE: &str = "native-peers.json";

/// Ends the session as a SIGKILL does: the kernel lets go of its lock, and
/// nothing is undone.
pub fn kill(peers: Peers<impl Firmware + From<Fake>>) {
    let mut peers = ManuallyDrop::new(peers);
    peers.ledger._lock.0.unlock().unwrap();
    // The test's own is then the last, and takes the run directory with it.
    peers.firmware = Fake::default().into();
}

/// What the file says is ours, by its peer: registered, and pinned.
pub fn recorded(firmware: &Fake) -> Vec<(MacAddr, bool, bool)> {
    let Some(text) = firmware.run().read(FILE) else {
        return Vec::new();
    };
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    let peers = saved["peers"].as_array().unwrap().iter();
    peers
        .map(|peer| {
            let mac = peer["mac"].as_str().unwrap().parse().unwrap();
            let registered = peer["registered"].as_bool().unwrap();
            (mac, registered, !peer["neighbour"].is_null())
        })
        .collect()
}

/// A shared radio whose owner registered 9 and gave it a neighbour entry, and
/// gave 2 only that, after a session that also had 1 and 2 near was killed.
fn killed() -> Fake {
    let firmware = shared(&[9]);
    firmware.with(|state| state.neighbours = vec![mac(9), mac(2)]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[1, 2, 9]);
    peers.poll().unwrap();
    kill(peers);
    assert_eq!(registered(&firmware), [mac(9), mac(1), mac(2)]);
    assert_eq!(reachable(&firmware), [mac(9), mac(2), mac(1)]);
    let ours = [(mac(1), true, false), (mac(2), true, false)];
    assert_eq!(recorded(&firmware), ours);
    firmware
}

/// Only what the owner put there is left, and nothing is recorded.
fn assert_owners_alone(firmware: &Fake) {
    assert_eq!(registered(firmware), [mac(9)]);
    assert_eq!(neighbours(firmware), [mac(9), mac(2)]);
    assert!(!firmware.run().file(FILE).exists());
}

#[test]
fn the_next_session_takes_out_what_a_killed_one_left_and_nothing_else() {
    let firmware = killed();
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    assert_owners_alone(&firmware);
    // One of them is still near, and one is new.
    near(&firmware, &[1, 3]);
    peers.poll().unwrap();
    assert_eq!(registered(&firmware), [mac(9), mac(1), mac(3)]);
    assert_eq!(
        reachable(&firmware),
        [mac(9), mac(2), mac(1), mac(3)],
        "in reach"
    );
    drop(peers);
    assert_owners_alone(&firmware);
}

#[test]
fn the_daemons_start_takes_it_out_before_there_is_a_session() {
    let firmware = killed();
    let open = |index| {
        assert_eq!(index, INDEX);
        Ok(firmware.clone())
    };
    reclaim(&firmware.run(), Some(INDEX), false, open).unwrap();
    assert_owners_alone(&firmware);
    // With nothing left, or no interface, the radio isn't even asked.
    let never = |_| -> io::Result<Fake> { panic!("nothing to take out") };
    reclaim(&firmware.run(), Some(INDEX), false, never).unwrap();
    let firmware = killed();
    reclaim(&firmware.run(), None, false, never).unwrap();
}

#[test]
fn eight_places_a_killed_session_filled_are_free_for_new_peers() {
    for theirs in [&[][..], &[21, 22, 23]] {
        let firmware = shared(theirs);
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1, 2, 3, 4, 5, 6, 7, 8]);
        peers.poll().unwrap();
        kill(peers);
        assert_eq!(registered(&firmware).len(), wire::MAX_PEERS, "all taken");
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        let theirs: Vec<_> = theirs.iter().copied().map(mac).collect();
        assert_eq!(registered(&firmware), theirs);
        assert!(neighbours(&firmware).is_empty());
        near(&firmware, &[11, 12, 13, 14, 15]);
        peers.poll().unwrap();
        let new = [11, 12, 13, 14, 15].map(mac);
        assert_eq!(registered(&firmware), [&theirs[..], &new].concat());
        drop(peers);
        assert_eq!(registered(&firmware), theirs);
    }
}

#[test]
fn without_a_record_that_makes_sense_nothing_is_taken_out() {
    let whole = killed().run().read(FILE).unwrap();
    let other = whole.replace("\"index\": 9", "\"index\": 8");
    assert_ne!(whole, other);
    for text in [None, Some(""), Some("{"), Some(&whole[1..]), Some(&other)] {
        let firmware = killed();
        match text {
            None => firmware.run().remove(FILE),
            Some(text) => firmware.run().write(FILE, text.as_bytes()).unwrap(),
        }
        let left = (registered(&firmware), neighbours(&firmware));
        reclaim(
            &firmware.run(),
            Some(INDEX),
            false,
            |_| Ok(firmware.clone()),
        )
        .unwrap();
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1]);
        peers.poll().unwrap();
        quiet(&firmware, &mut peers);
        drop(peers);
        assert_eq!((registered(&firmware), neighbours(&firmware)), left);
        assert!(!firmware.run().file(FILE).exists(), "{text:?}");
    }
}

/// A session that turned the radio at 9 on is killed, and by the next start
/// the interface is another, at 10, whose owner registered 9.
#[test]
fn a_killed_sessions_radio_says_nothing_of_the_one_in_its_place() {
    const NEXT: u32 = INDEX + 1;
    let made = |index| Step::NativeInterface {
        station: "wlan0".into(),
        index,
    };
    let on = Step::NativeAwdl { index: INDEX };
    let whole = killed_alone().run().read(FILE).unwrap();
    for steps in [
        vec![on.clone()],
        vec![made(Some(INDEX)), on],
        vec![made(None)],
    ] {
        let firmware = shared(&[9]);
        let run = firmware.run();
        let mut journal = Journal::open(&run).unwrap();
        for step in &steps {
            journal.record(step.clone()).unwrap();
        }
        drop(journal);
        let left = started_awdl(&Journal::left(&run), NEXT);
        assert!(!left, "{steps:?}");
        // Nor does the ledger, even with the new one turned on by a session.
        for activated in [left, true] {
            for text in [&whole[..], "", "{", "[]"] {
                run.write(FILE, text.as_bytes()).unwrap();
                let open = |_| Ok(firmware.clone());
                reclaim(&run, Some(NEXT), activated, open).unwrap();
                assert_eq!(registered(&firmware), [mac(9)], "{activated} {text}");
                assert!(!run.file(FILE).exists());
            }
        }
        assert!(firmware.with(|state| state.sets.is_empty()));
    }
}

#[test]
fn a_change_recorded_but_never_made_takes_out_nobody_elses() {
    // Killed in between, and somebody has an entry for 1 by the next start.
    for activated in [false, true] {
        let firmware = shared(if activated { &[] } else { &[9] });
        let theirs = registered(&firmware);
        let mut ledger = Ledger::open(&firmware.run(), INDEX).unwrap();
        assert!(ledger.save(vec![Held {
            mac: mac(1),
            registered: true,
            neighbour: activated.then(|| mac(1).link_local()),
        }]));
        drop(ledger);
        firmware.with(|state| state.neighbours = vec![mac(1)]);
        let peers = Peers::new(firmware.clone(), OWN, activated);
        assert!(peers.entries.iter().all(|entry| !entry.undone()));
        assert!(firmware.with(|state| state.sets.is_empty()));
        assert_eq!(registered(&firmware), theirs);
        assert_eq!(neighbours(&firmware), [mac(1)]);
        assert!(recorded(&firmware).is_empty());
    }
}

#[test]
fn a_killed_sessions_peers_stay_ours_while_they_cannot_be_told_or_will_not_go() {
    let cut = operations(&[mac(9), mac(1)])[..14].to_vec();
    for unwritable in [vec![], vec![wire::PEER_OP]] {
        for back in [false, true] {
            let firmware = killed();
            firmware.with(|state| {
                state.unwritable.clone_from(&unwritable);
                if state.unwritable.is_empty() {
                    state.peer_ops = vec![cut.clone()];
                }
            });
            let mut peers = Peers::new(firmware.clone(), OWN, false);
            assert_eq!(registered(&firmware), [mac(9), mac(1), mac(2)]);
            let ours = [(mac(1), true, false), (mac(2), true, false)];
            assert_eq!(recorded(&firmware), ours);
            firmware.with(|state| state.unwritable.clear());
            near(&firmware, if back { &[1, 2] } else { &[] });
            peers.poll().unwrap();
            let left = if back { 3 } else { 1 };
            assert_eq!(registered(&firmware).len(), left);
            drop(peers);
            assert_owners_alone(&firmware);
        }
    }
}

/// A radio turned on here, by a session that had 1 and 2 near when it was
/// killed. Somebody had given 2 a neighbour entry before.
fn killed_alone() -> Fake {
    let firmware = Fake::default();
    firmware.with(|state| state.neighbours = vec![mac(2)]);
    let mut peers = Peers::new(firmware.clone(), OWN, true);
    near(&firmware, &[1, 2]);
    peers.poll().unwrap();
    kill(peers);
    assert_eq!(neighbours(&firmware), [mac(2), mac(1)]);
    let ours = [(mac(1), true, true), (mac(2), true, false)];
    assert_eq!(recorded(&firmware), ours);
    firmware
}

#[test]
fn what_would_not_go_at_the_end_is_left_to_the_next_session() {
    for (activated, firmware) in [(false, killed()), (true, killed_alone())] {
        let ours = recorded(&firmware);
        firmware.with(|state| {
            state.unwritable = vec![wire::PEER_OP];
            state.stuck = usize::MAX;
        });
        for _ in 0..2 {
            let open = |_| Ok(firmware.clone());
            reclaim(&firmware.run(), Some(INDEX), activated, open).unwrap();
            assert_eq!(recorded(&firmware), ours);
        }
        firmware.with(|state| {
            state.unwritable.clear();
            state.stuck = 0;
        });
        drop(Peers::new(firmware.clone(), OWN, activated));
        if activated {
            assert!(registered(&firmware).is_empty() && recorded(&firmware).is_empty());
            assert_eq!(neighbours(&firmware), [mac(2)]);
        } else {
            assert_owners_alone(&firmware);
        }
    }
}

#[test]
fn a_pin_left_on_a_radio_that_is_somebody_elses_by_now_waits_for_one_that_is_not() {
    let firmware = killed_alone();
    let pin = [(mac(1), false, true)];
    for _ in 0..2 {
        let mut peers = Peers::new(firmware.clone(), OWN, false);
        near(&firmware, &[1]);
        peers.poll().unwrap();
        quiet(&firmware, &mut peers);
        assert_eq!(recorded(&firmware), pin);
        drop(peers);
        assert!(registered(&firmware).is_empty());
        assert_eq!(neighbours(&firmware), [mac(2), mac(1)]);
        assert_eq!(recorded(&firmware), pin);
    }
    drop(Peers::new(firmware.clone(), OWN, true));
    assert_eq!(neighbours(&firmware), [mac(2)]);
    assert!(recorded(&firmware).is_empty());
}

#[test]
fn a_record_that_will_not_read_once_is_kept_for_the_next_start() {
    let firmware = killed();
    let (file, aside) = (firmware.run().file(FILE), firmware.run().file("aside"));
    // The address space of a process has nothing at 0, so this fails with EIO.
    std::fs::rename(&file, &aside).unwrap();
    std::os::unix::fs::symlink("/proc/self/mem", &file).unwrap();
    let never = |_| -> io::Result<Fake> { panic!("nothing is known") };
    let error = reclaim(&firmware.run(), Some(INDEX), false, never).unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::EIO));
    assert!(file.is_symlink(), "it was not taken for a bad one");
    std::fs::rename(&aside, &file).unwrap();
    let open = |_| Ok(firmware.clone());
    reclaim(&firmware.run(), Some(INDEX), false, open).unwrap();
    assert_owners_alone(&firmware);
}

#[test]
fn nothing_is_put_in_that_cannot_be_recorded() {
    for activated in [false, true] {
        let firmware = Fake::default();
        // Nothing can be renamed over a directory.
        let blocked = firmware.run().file(FILE);
        let mut peers = Peers::new(firmware.clone(), OWN, activated);
        std::fs::create_dir(&blocked).unwrap();
        near(&firmware, &[1]);
        assert_eq!(peers.poll().unwrap().len(), 1, "it is still seen");
        assert!(registered(&firmware).is_empty() && neighbours(&firmware).is_empty());
        std::fs::remove_dir(&blocked).unwrap();
        peers.poll().unwrap();
        assert_eq!(registered(&firmware), [mac(1)]);
        assert_eq!(recorded(&firmware), [(mac(1), true, activated)]);
    }
}

/// Checks on every change that the file has said so since before it.
struct Checked(Fake);

impl Checked {
    fn assert_recorded(&self, wanted: MacAddr, of: impl Fn(&(MacAddr, bool, bool)) -> bool) {
        let recorded = recorded(&self.0);
        let found = recorded.iter().find(|(mac, ..)| *mac == wanted);
        assert!(found.is_some_and(of), "{wanted}: {recorded:?}");
    }
}

impl Firmware for Checked {
    fn get(&mut self, name: &str, len: usize) -> io::Result<Vec<u8>> {
        self.0.get(name, len)
    }

    fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let peer = MacAddr(data[2..8].try_into().unwrap());
        self.assert_recorded(peer, |(_, registered, _)| *registered);
        self.0.set(name, data)
    }

    fn offer(&mut self, mac: MacAddr) -> io::Result<()> {
        self.0.offer(mac)
    }

    fn pin(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.assert_recorded(mac, |(.., pinned)| *pinned);
        self.0.pin(mac)
    }

    fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.0.unpinned(mac)
    }

    fn unpin(&mut self, mac: MacAddr) -> io::Result<()> {
        self.assert_recorded(mac, |(.., pinned)| *pinned);
        self.0.unpin(mac)
    }
}

#[test]
fn a_change_is_recorded_before_it_is_made_and_until_it_is_undone() {
    for activated in [false, true] {
        let firmware = Fake::default();
        let ledger = Ledger::open(&firmware.run(), INDEX).unwrap();
        let mut peers = Peers::restore(Checked(firmware.clone()), OWN, activated, ledger);
        if !activated {
            firmware.with(|state| state.registered = vec![mac(9)]);
        }
        let theirs = registered(&firmware);
        near(&firmware, &[1, 2]);
        peers.poll().unwrap();
        let all = [&theirs[..], &[mac(1), mac(2)]].concat();
        assert_eq!(registered(&firmware), all);
        near(&firmware, &[2]);
        for _ in 0..GONE {
            peers.poll().unwrap();
        }
        assert_eq!(registered(&firmware), [&theirs[..], &[mac(2)]].concat());
        assert_eq!(recorded(&firmware), [(mac(2), true, activated)]);
        drop(peers);
        assert_eq!(registered(&firmware), theirs);
        assert!(neighbours(&firmware).is_empty() && recorded(&firmware).is_empty());
    }
}
