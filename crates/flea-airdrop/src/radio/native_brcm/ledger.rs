//! What this put into the firmware and the neighbour table, kept on disk. A
//! shared radio outlives a killed process, and the firmware doesn't say who
//! registered a peer, so without this ours would pass for its owner's.
//!
//! The file lies beside the recovery [journal](crate::radio::journal) and is
//! kept like it: written whole before each change, and locked by its owner.
//! It's one of its own as peers go in any order, while the journal is undone
//! backwards, and as one that can't be read mustn't keep Wi-Fi down.
//!
//! A neighbour entry is in it only if it was pinned, on a radio turned on here,
//! and also carries our mark in the kernel. A registration has none: one the
//! owner made again after ours had gone, all before the next start, is taken
//! for ours.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::net::Ipv6Addr;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::peers::{Peers, MAX_PINS};
use crate::radio::brcm::iovar::{Firmware, Kernel};
use crate::radio::brcm::wire;
use crate::radio::rundir::{Lock, RunDir};
use crate::radio::types::MacAddr;

const FILE: &str = "native-peers.json";
const LOCK: &str = "native-peers.lock";
/// More than the file ever takes: at most 72 peers, some 130 bytes each.
const MAX_BYTES: u64 = 16 * 1024;

/// What is ours of one peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Held {
    #[serde(with = "text")]
    pub mac: MacAddr,
    pub registered: bool,
    /// Where its permanent neighbour entry is.
    pub neighbour: Option<Ipv6Addr>,
}

/// The file. An interface that was made again has another index, and took
/// everything that was on the old one with it.
#[derive(Serialize, Deserialize)]
struct Saved {
    index: u32,
    peers: Vec<Held>,
}

/// The file, locked for as long as this value lives.
pub(super) struct Ledger {
    run: RunDir,
    index: u32,
    held: Vec<Held>,
    /// The file is there, but says nothing that counts here.
    stale: bool,
    failing: bool,
    pub(super) _lock: Lock,
}

impl Ledger {
    /// Locks the file and reads what a dead session left on this interface.
    /// One that makes no sense says nothing is ours, so nothing is removed.
    /// One that won't read may well make sense, so it stays for a later try.
    pub(super) fn open(run: &RunDir, index: u32) -> io::Result<Ledger> {
        run.create()?;
        let lock = run.lock(LOCK)?;
        let path = run.file(FILE);
        let (held, stale) = match read(&path)?.map(|bytes| parse(&bytes)) {
            None => (Vec::new(), false),
            Some(Ok(saved)) if saved.index == index => (saved.peers, false),
            Some(Ok(_)) => (Vec::new(), true),
            Some(Err(error)) => {
                tracing::warn!("{}: {error}", path.display());
                (Vec::new(), true)
            }
        };
        Ok(Ledger {
            run: run.clone(),
            index,
            held,
            stale,
            failing: false,
            _lock: lock,
        })
    }

    pub(super) fn held(&self) -> &[Held] {
        &self.held
    }

    /// Has the file say `held`, and returns whether it does. After a failure
    /// it still says what it did.
    pub(super) fn save(&mut self, held: Vec<Held>) -> bool {
        if !self.stale && self.held == held {
            return true;
        }
        let saved = Saved {
            index: self.index,
            peers: held,
        };
        let result = if saved.peers.is_empty() {
            match fs::remove_file(self.run.file(FILE)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            self.run.write_json(FILE, &saved)
        };
        match result {
            Ok(()) => {
                self.held = saved.peers;
                self.stale = false;
                self.failing = false;
            }
            Err(error) => {
                if !std::mem::replace(&mut self.failing, true) {
                    tracing::warn!("recording the native AWDL peers: {error}");
                }
            }
        }
        !self.failing
    }
}

/// What the file says, if it's there, and no more of it than shows that it's
/// too much.
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// The peers in it, each with something of ours, which with the two limits
/// also limits how many there are.
fn parse(bytes: &[u8]) -> io::Result<Saved> {
    let invalid = |what| io::Error::new(io::ErrorKind::InvalidData, what);
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("this is more than Flea records"));
    }
    let saved: Saved = serde_json::from_slice(bytes)?;
    let empty = |held: &Held| !held.registered && held.neighbour.is_none();
    let registered = saved.peers.iter().filter(|held| held.registered).count();
    let mut pins = saved
        .peers
        .iter()
        .filter_map(|held| Some((held.mac, held.neighbour?)));
    let macs: HashSet<_> = saved.peers.iter().map(|held| held.mac).collect();
    if registered > wire::MAX_PEERS
        || pins.clone().count() > MAX_PINS
        || pins.any(|(mac, address)| address != mac.link_local())
        || macs.len() != saved.peers.len()
        || saved.peers.iter().any(empty)
    {
        return Err(invalid("these are not peers Flea recorded"));
    }
    Ok(saved)
}

mod text {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    use super::MacAddr;

    pub fn serialize<S: Serializer>(mac: &MacAddr, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(mac)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<MacAddr, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

impl Peers<Kernel> {
    pub(super) fn open(
        run: &RunDir,
        index: u32,
        own: MacAddr,
        activated: bool,
    ) -> io::Result<Self> {
        let ledger = Ledger::open(run, index)?;
        Ok(Peers::restore(Kernel::open(index)?, own, activated, ledger))
    }
}

/// Takes out what a killed session left on a radio that is still up, with
/// `index` its interface. `activated` says that session turned this radio on.
/// What won't go stays recorded for the next session.
pub(super) fn reclaim<F: Firmware>(
    run: &RunDir,
    index: Option<u32>,
    activated: bool,
    open: impl FnOnce(u32) -> io::Result<F>,
) -> io::Result<()> {
    let Some(index) = index else {
        return Ok(());
    };
    if !run.file(FILE).try_exists()? {
        return Ok(());
    }
    let mut ledger = Ledger::open(run, index)?;
    if ledger.stale {
        // None of it is about this interface, which is then no session's to
        // clear, whoever turned it on.
        ledger.save(Vec::new());
        return Ok(());
    }
    // Only a poll needs our own address, and this one never polls.
    let nobody = MacAddr::BROADCAST;
    drop(Peers::restore(open(index)?, nobody, activated, ledger));
    Ok(())
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
