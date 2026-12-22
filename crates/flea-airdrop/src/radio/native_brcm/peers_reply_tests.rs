//! An answer that never came leaves it open whether a change was made, so it
//! stays ours until a read, or taking it out, has settled that. And a radio
//! somebody else uses is never asked to change a neighbour entry.

use super::crash::{kill, recorded};
use super::*;
use crate::radio::native_brcm::ledger::reclaim;

const PIN: &str = "pin";

/// What a change that may have been made is answered with: nothing, or an error
/// the kernel can come to with the firmware done.
const LOST: [Option<i32>; 6] = [
    None,
    Some(libc::ENOMEM),
    Some(libc::ENOBUFS),
    Some(libc::EMSGSIZE),
    Some(libc::EINVAL),
    Some(libc::EIO),
];

/// Loses the answer to one kind of change, which it makes or doesn't.
struct Unanswered {
    fake: Fake,
    what: &'static str,
    made: bool,
    code: Option<i32>,
}

impl From<Fake> for Unanswered {
    fn from(fake: Fake) -> Self {
        Unanswered {
            fake,
            what: "",
            made: true,
            code: None,
        }
    }
}

impl Unanswered {
    fn answer<T>(
        &mut self,
        what: &str,
        change: impl FnOnce(&mut Fake) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.what != what {
            return change(&mut self.fake);
        }
        if self.made {
            change(&mut self.fake)?;
        }
        let silence = || io::Error::new(io::ErrorKind::TimedOut, "no answer");
        Err(self.code.map_or_else(silence, io::Error::from_raw_os_error))
    }
}

impl Firmware for Unanswered {
    fn get(&mut self, name: &str, len: usize) -> io::Result<Vec<u8>> {
        self.fake.get(name, len)
    }

    fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        let what = if data[1] == 0 { name } else { "removal" };
        self.answer(what, |fake| fake.set(name, data))
    }

    fn offer(&mut self, mac: MacAddr) -> io::Result<()> {
        self.fake.offer(mac)
    }

    fn pin(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.answer(PIN, |fake| fake.pin(mac))
    }

    fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.fake.unpinned(mac)
    }

    fn unpin(&mut self, mac: MacAddr) -> io::Result<()> {
        self.fake.unpin(mac)
    }
}

/// A session on a radio with 1 near that lost the answer to `what`.
fn unanswered(
    what: &'static str,
    made: bool,
    activated: bool,
    code: Option<i32>,
) -> (Fake, Peers<Unanswered>) {
    let fake = shared(if activated { &[] } else { &[9] });
    let ledger = Ledger::open(&fake.run(), INDEX).unwrap();
    let firmware = Unanswered {
        fake: fake.clone(),
        what,
        made,
        code,
    };
    let mut peers = Peers::restore(firmware, OWN, activated, ledger);
    near(&fake, &[1]);
    peers.poll().unwrap();
    let ours = [(mac(1), true, activated)];
    assert_eq!(recorded(&fake), ours, "{what} {code:?}");
    (fake, peers)
}

/// A pin, and a registration on either kind of radio, with each lost answer.
fn changes() -> impl Iterator<Item = (&'static str, bool, Option<i32>)> {
    let kinds = [(PIN, true), (wire::PEER_OP, true), (wire::PEER_OP, false)];
    let each = |(what, activated)| LOST.map(|code| (what, activated, code));
    kinds.into_iter().flat_map(each)
}

#[test]
fn a_change_made_without_an_answer_is_taken_out_at_the_end_or_the_next_start() {
    for (what, activated, code) in changes() {
        for (reads, killed) in [(0, false), (0, true), (2, false), (2, true)] {
            let (fake, mut peers) = unanswered(what, true, activated, code);
            for _ in 0..reads {
                peers.poll().unwrap();
            }
            assert!(registered(&fake).contains(&mac(1)));
            assert_eq!(neighbours(&fake).contains(&mac(1)), activated);
            assert_eq!(recorded(&fake), [(mac(1), true, activated)]);
            if killed {
                kill(peers);
            } else {
                drop(peers);
            }
            let open = |_| Ok(fake.clone());
            reclaim(&fake.run(), Some(INDEX), activated, open).unwrap();
            let theirs = if activated { vec![] } else { vec![mac(9)] };
            let case = format!("{what} {code:?} {reads} {killed}");
            assert_eq!(registered(&fake), theirs, "{case}");
            assert!(neighbours(&fake).is_empty(), "{case}");
            assert!(recorded(&fake).is_empty());
        }
    }
}

#[test]
fn a_change_that_was_never_made_is_found_out_and_made_on_the_next_read() {
    for (what, activated, code) in changes() {
        let (fake, mut peers) = unanswered(what, false, activated, code);
        let there = |fake: &Fake| match what {
            PIN => neighbours(fake).contains(&mac(1)),
            _ => registered(fake).contains(&mac(1)),
        };
        assert!(!there(&fake), "{what}");
        peers.firmware.what = "";
        peers.poll().unwrap();
        assert!(there(&fake), "{what}");
        assert_eq!(recorded(&fake), [(mac(1), true, activated)]);
        drop(peers);
        assert!(!there(&fake) && recorded(&fake).is_empty());
    }
}

#[test]
fn a_refusal_is_an_answer_and_leaves_nothing_recorded() {
    let firmware = shared(&[]);
    firmware.with(|state| state.unwritable = vec![wire::PEER_OP]);
    let mut peers = Peers::new(firmware.clone(), OWN, false);
    near(&firmware, &[1]);
    peers.poll().unwrap();
    assert!(recorded(&firmware).is_empty());
    assert!(peers.entries.iter().all(|entry| !entry.undone()));
}

/// A radio somebody else uses, where no neighbour entry may be changed.
struct Theirs(Fake);

impl Firmware for Theirs {
    fn get(&mut self, name: &str, len: usize) -> io::Result<Vec<u8>> {
        self.0.get(name, len)
    }

    fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        self.0.set(name, data)
    }

    fn offer(&mut self, mac: MacAddr) -> io::Result<()> {
        self.0.offer(mac)
    }

    fn pin(&mut self, mac: MacAddr) -> io::Result<bool> {
        panic!("{mac} was pinned")
    }

    fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool> {
        panic!("{mac} was to be pinned")
    }

    fn unpin(&mut self, mac: MacAddr) -> io::Result<()> {
        panic!("{mac} was taken out")
    }
}

#[test]
fn a_shared_radios_neighbours_are_only_ever_offered() {
    let fake = shared(&[9]);
    // A pin a dead session of ours left there is no exception.
    let mut ledger = Ledger::open(&fake.run(), INDEX).unwrap();
    assert!(ledger.save(vec![Held {
        mac: mac(3),
        registered: true,
        neighbour: Some(mac(3).link_local()),
    }]));
    drop(ledger);
    let open = |_| Ok(Theirs(fake.clone()));
    reclaim(&fake.run(), Some(INDEX), false, open).unwrap();
    let ledger = Ledger::open(&fake.run(), INDEX).unwrap();
    let mut peers = Peers::restore(Theirs(fake.clone()), OWN, false, ledger);
    near(&fake, &[1, 2, 3, 9]);
    peers.poll().unwrap();
    assert_eq!(reachable(&fake), [1, 2, 3, 9].map(mac));
    // One the kernel dropped is offered again while its peer is near.
    fake.with(|state| state.offered.retain(|held| *held != mac(2)));
    peers.poll().unwrap();
    assert!(reachable(&fake).contains(&mac(2)));
    near(&fake, &[]);
    for _ in 0..2 * GONE {
        peers.poll().unwrap();
    }
    assert_eq!(registered(&fake), [mac(9)]);
    drop(peers);
    assert_eq!(recorded(&fake), [(mac(3), false, true)]);
}
