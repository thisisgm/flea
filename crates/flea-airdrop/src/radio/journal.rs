//! The recovery journal: each change a radio session makes to the kernel
//! and NetworkManager, recorded before it's made, in a file locked by the
//! process that owns the radio. Undoing a session replays it backwards, so
//! a session that died halfway, or a process killed outright, is undone
//! the same way as an orderly teardown: by whoever opens the journal next.
//!
//! The file is JSON, replaced whole on every change, and lives in the run
//! directory (`/run/flea-airdrop/journal.json`), which outlives the process but not
//! a reboot, as the changes themselves don't.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::radio::brcm::{Awdl0, Native};
use crate::radio::rundir::{Lock, Process, RunDir};
use crate::radio::sys::Ops;

const FILE: &str = "journal.json";
const LOCK: &str = "journal.lock";

/// How long NetworkManager gets to reconnect a station by itself before
/// the recorded connection is brought up. Autoconnect took 3 s on an AX211.
const AUTOCONNECT_WAIT: Duration = Duration::from_secs(10);

/// One change, by what undoes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum Step {
    /// A process the session started (hostapd): stop it.
    Process {
        what: String,
        process: Process,
    },
    /// An interface the session added: delete it.
    Interface {
        name: String,
    },
    /// Shared mode, on drivers whose station stops receiving after a monitor
    /// interface goes: reconnect it once one has been deleted.
    Reconnect {
        station: String,
    },
    /// The station, taken from NetworkManager and down: give it back, and
    /// see that it reconnects to `connection`, the one it had.
    Station {
        station: String,
        connection: Option<String>,
    },
    /// The station made into the cell or a monitor: make it a station.
    StationType {
        station: String,
    },
    /// An interface's `disable_ipv6` before the session set it.
    Ipv6 {
        iface: String,
        disable_ipv6: String,
    },
    /// mt76's power management settings before the session.
    Mt76 {
        dir: PathBuf,
        runtime_pm: String,
        deep_sleep: String,
    },
    /// The regulatory domain before the session asked for another.
    Regdom {
        alpha2: String,
    },
    NativeFlags {
        index: u32,
        flags: u32,
    },
    /// The native AWDL interface, made on this station: delete it. Its index
    /// is known once it's there, and nothing is deleted without.
    NativeInterface {
        station: String,
        #[serde(default)]
        index: Option<u32>,
    },
    /// AWDL turned on in the firmware behind this interface: turn it off.
    NativeAwdl {
        index: u32,
    },
}

/// The journal, locked for as long as this value lives.
pub struct Journal {
    run: RunDir,
    steps: Vec<Step>,
    _lock: Lock,
}

/// What undoing carries from one step to the steps before it.
#[derive(Default)]
struct Undo {
    /// An interface was deleted, or had already gone, as one does when
    /// the radio is lost (for [`Step::Reconnect`]).
    deleted: bool,
    /// The station's type was changed back (for [`Step::Station`]).
    converted: bool,
}

impl Journal {
    /// Locks the journal and reads what a previous owner left. Fails if
    /// another process holds it.
    pub fn open(run: &RunDir) -> io::Result<Journal> {
        run.create()?;
        let lock = run.lock(LOCK)?;
        let steps = match run.read(FILE) {
            None => Vec::new(),
            Some(text) => serde_json::from_str(&text).map_err(|e| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}: {e}", run.file(FILE).display()),
                )
            })?,
        };
        Ok(Journal {
            run: run.clone(),
            steps,
            _lock: lock,
        })
    }

    /// What a previous owner left, only looked at: whoever undoes it takes the
    /// lock. One that can't be read says nothing here.
    pub fn left(run: &RunDir) -> Vec<Step> {
        run.read_json(FILE).unwrap_or_default()
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Records a change about to be made.
    pub fn record(&mut self, step: Step) -> io::Result<()> {
        self.steps.push(step);
        self.save()
    }

    /// Drops the newest step, for a change that was recorded but not made.
    pub fn discard_last(&mut self) -> io::Result<()> {
        self.steps.pop();
        self.save()
    }

    /// Says more of the newest step.
    pub fn amend_last(&mut self, step: Step) -> io::Result<()> {
        self.steps.pop();
        self.record(step)
    }

    fn save(&self) -> io::Result<()> {
        if self.steps.is_empty() {
            self.run.remove(FILE);
            return Ok(());
        }
        self.run.write_json(FILE, &self.steps)
    }

    /// Undoes every change, newest first, dropping each from the journal as
    /// it's undone. Stops, keeping the rest for the next try, only where a
    /// step that later ones depend on fails: a station that can't be made a
    /// station again. AWDL that won't go off stays in the journal by itself,
    /// for the next try, and keeps nothing before it from being undone.
    pub fn undo(&mut self, ops: &dyn Ops) -> Result<(), String> {
        self.undo_with(ops, &Awdl0)
    }

    fn undo_with(&mut self, ops: &dyn Ops, native: &dyn Native) -> Result<(), String> {
        let mut state = Undo::default();
        let mut at = self.steps.len();
        while at > 0 {
            at -= 1;
            let step = self.steps[at].clone();
            match undo(ops, native, &step, &mut state) {
                // Off is off, however often it was recorded. One left here
                // would turn off what somebody else turns on next.
                Ok(true) if matches!(step, Step::NativeAwdl { .. }) => {
                    let before = self.steps[..at].iter().filter(|s| **s == step);
                    at -= before.count();
                    self.steps.retain(|s| *s != step);
                }
                // Each session can add the one that stayed again; one will do.
                Ok(done) if done || self.steps[at + 1..].contains(&step) => {
                    self.steps.remove(at);
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = self.save();
                    return Err(e);
                }
            }
            let _ = self.save();
        }
        Ok(())
    }
}

/// Undoes one step, and says whether that's settled.
fn undo(ops: &dyn Ops, native: &dyn Native, step: &Step, state: &mut Undo) -> Result<bool, String> {
    tracing::debug!(?step, "undo");
    match step {
        Step::Process { what, process } => {
            if !process.stop(Duration::from_secs(2)) {
                tracing::warn!("{what} (process {}) won't exit", process.pid);
            }
        }
        Step::Interface { name } => {
            if ops.exists(name) {
                if ops.iface_type(name).as_deref() == Some("IBSS") {
                    let _ = ops.leave_ibss(name);
                }
                let _ = ops.set_up(name, false);
                match ops.del_iface(name) {
                    Ok(()) => state.deleted = true,
                    Err(e) => tracing::warn!("deleting {name}: {e}"),
                }
            } else {
                state.deleted = true;
            }
        }
        Step::Reconnect { station } => {
            // Some drivers' stations stop receiving after a monitor
            // interface is deleted (the MT7925), and reloading the driver
            // isn't ours to do. A fresh association right after the delete
            // has kept it healthy in every teardown tested.
            if state.deleted {
                ops.sleep(Duration::from_secs(1));
                ops.reconnect(station);
            }
        }
        Step::StationType { station } => {
            let kind = ops.iface_type(station);
            if kind.is_some() && kind.as_deref() != Some("managed") {
                if kind.as_deref() == Some("IBSS") {
                    let _ = ops.leave_ibss(station);
                }
                let _ = ops.set_up(station, false);
                ops.set_kind(station, crate::radio::nl80211::Kind::Station)
                    .map_err(|e| {
                        format!(
                            "Wi-Fi ({station}) is still set up for the last session and couldn't be made a station again ({e}). Restarting the computer fixes it."
                        )
                    })?;
            }
            state.converted = true;
        }
        Step::Ipv6 {
            iface,
            disable_ipv6,
        } => {
            let _ = ops.sysctl(&format!("net/ipv6/conf/{iface}/disable_ipv6"), disable_ipv6);
        }
        Step::Mt76 {
            dir,
            runtime_pm,
            deep_sleep,
        } => {
            let _ = ops.write(&dir.join("runtime-pm"), runtime_pm);
            let _ = ops.write(&dir.join("deep-sleep"), deep_sleep);
        }
        Step::Regdom { alpha2 } => {
            if let Err(e) = ops.set_regdom(alpha2) {
                tracing::warn!("restoring the regulatory domain {alpha2}: {e}");
            }
        }
        Step::NativeFlags { index, flags } => {
            if native.index() == Some(*index) {
                native
                    .set_flags(*index, *flags)
                    .map_err(|error| error.to_string())?;
            }
        }
        Step::NativeAwdl { index } => {
            if native.index() == Some(*index)
                && let Err(error) = native.stop(*index)
            {
                tracing::warn!("turning AWDL off in the firmware: {error}");
                return Ok(error.raw_os_error() == Some(libc::ENODEV));
            }
        }
        Step::NativeInterface { station, index } => {
            // Another one is somebody else's. A step without an index is one its
            // session ended in before it saw the interface, so whoever made the
            // one that's there can't be told, and it stays.
            if index.is_some() && native.index() == *index {
                native.destroy(station).map_err(|error| error.to_string())?;
            }
        }
        Step::Station {
            station,
            connection,
        } => {
            let _ = ops.set_up(station, true);
            ops.set_managed(station, true);
            give_back(ops, station, connection.as_deref(), state.converted);
        }
    }
    Ok(true)
}

/// NetworkManager reconnects a station by itself once it has it back, if
/// the connection has autoconnect on. Otherwise nothing would, so a station
/// it hasn't reconnected in [`AUTOCONNECT_WAIT`] gets the connection it had
/// brought up. One whose type was changed gets it at once: NetworkManager
/// can find it unavailable for a moment, and then leaves it. Three tries
/// either way.
fn give_back(ops: &dyn Ops, station: &str, connection: Option<&str>, converted: bool) {
    let Some(uuid) = connection.filter(|u| is_uuid(u)) else {
        // It wasn't connected: nothing to reconnect to.
        return;
    };
    if !converted {
        let mut waited = Duration::ZERO;
        while waited < AUTOCONNECT_WAIT {
            if ops.nm_connection(station).is_some() {
                return;
            }
            ops.sleep(Duration::from_secs(1));
            waited += Duration::from_secs(1);
        }
    }
    for _ in 0..3 {
        match ops.connection_up(uuid, station) {
            Ok(()) => return,
            Err(e) => tracing::debug!("bringing {uuid} up on {station}: {e}"),
        }
        ops.sleep(Duration::from_secs(1));
    }
    tracing::warn!("{station} is a station again, but didn't reconnect to {uuid}");
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
