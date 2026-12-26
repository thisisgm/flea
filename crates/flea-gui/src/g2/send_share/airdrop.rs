//! One window coordinates the bundled AirDrop CLI and its discovery and receive surfaces.
use super::airdrop_shared::{Seen, Shared};
use super::seams::Wire;
use flea::i18n::I18n;
use flea::ui_logic_send_share::airdrop::{self as cli, Adapter, Readiness};

// A doctor answer is good this long; the card and the AirDrop daemon rarely change under an open window.
const DOCTOR_FRESH_MS: u64 = 30_000;
// After a browse that failed, a menu opened sooner than this does not start another.
const BROWSE_GAP_MS: u64 = 1_000;
// Files saved this close together are one transfer, said as a count.
const RECEIVED_GROUP_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Radio {
    #[default]
    Off,
    // `flea-airdrop radio up` runs but awdl0 is not up yet.
    Starting,
    On,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proc {
    Radio,
    Receive,
    Browse,
}

impl Proc {
    pub const ALL: [Proc; 3] = [Proc::Radio, Proc::Receive, Proc::Browse];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    // A captured `flea-airdrop doctor --json`, answered through doctor_done with its generation.
    Doctor(u64, Vec<String>),
    // A long run whose lines come back through line() and whose exit code through ended(), under its generation.
    Start(Proc, u64, Vec<String>),
    // SIGTERM, so `flea-airdrop radio up` gives Wi-Fi back before it exits.
    Stop(Proc),
    Say(String, bool),
    // The menu and the plugin page draw again.
    Refresh,
    // Another window owns the radio: its owner is asked to stop, off the window's thread.
    AskStop,
    StopReceiver,
    ReconcileFolder,
}

#[derive(Default)]
enum Teardown {
    #[default]
    Idle,
    Owned {
        pending: [Option<u64>; 2],
        error: String,
    },
    External,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum RadioStart {
    #[default]
    Normal,
    Restart,
}

#[derive(Default)]
pub struct AirDrop {
    pub adapter: Adapter,
    pub(super) program: String,
    doctor_gen: u64,
    // The doctor generation whose answer is awaited, if one is.
    doctor_wait: Option<u64>,
    doctor_at_ms: Option<u64>,
    // This window's own radio; another window's is `elsewhere`, read from `shared`.
    pub radio: Radio,
    elsewhere: Radio,
    elsewhere_audience: Option<&'static str>,
    elsewhere_folder: Option<String>,
    pub(crate) shared: Shared,
    // Each Receiving choice counts up, so a look taken before the latest one never lands.
    pub(super) asks: u64,
    pub(super) edit: Option<super::airdrop_edit::ReceiveEdit>,
    // Each shut menu counts up, so a menu open still waiting for its look starts no browse.
    pub(super) menus: u64,
    // The folder of a Receiving On still waiting for its look, whose withdrawal an Off meanwhile asks again.
    pub(super) on_wait: Option<String>,
    watching: bool,
    // The machine's lock stays held until both lease holders have exited.
    teardown: Teardown,
    pub(super) teardown_epoch: u64,
    // Receiving On asked while the machine's radio was still going down: the folder it starts with once free.
    again: Option<String>,
    pub(super) start: RadioStart,
    // One generation per process kind, so a line or exit from a run already replaced changes nothing.
    gens: [u64; Proc::ALL.len()],
    // The last error from the radio and the receiver, for the sentence said when either fails.
    said: String,
    pub(super) status: Option<cli::Status>,
    pub(super) queries: super::airdrop_config::Queries,
    pub(super) audience: Option<&'static str>,
    browsing: bool,
    browse_at_ms: u64,
    pub(super) browse_failed_ms: Option<u64>,
    listen: Listen,
    // When the last file was saved, and how many its transfer has saved so far.
    received: Option<(u64, usize)>,
    folder: String,
    pub(super) downloads: String,
    devices: Vec<cli::Peer>,
    next: u64,
    sends: Vec<(u64, String)>,
}

fn slot(proc: Proc) -> usize {
    proc as usize
}

impl AirDrop {
    pub(crate) fn doctor_waiting(&self) -> bool {
        self.doctor_wait.is_some()
    }

    // The backend's facts name the CLI path, or nothing when it is not on PATH.
    pub fn facts(&mut self, program: &str) {
        if self.program != program {
            self.status = None;
            self.doctor_wait = None;
            self.doctor_at_ms = None;
        }
        self.program = program.to_string();
        if program.is_empty() {
            self.adapter = Adapter {
                readiness: Readiness::Missing,
                card: String::new(),
            };
            self.doctor_at_ms = None;
            // A doctor still running answers for a CLI that is gone, so its answer must not land.
            self.doctor_wait = None;
        } else if self.adapter.readiness == Readiness::Missing {
            self.adapter = Adapter::default();
        }
    }

    fn next_gen(&mut self, proc: Proc) -> u64 {
        self.gens[slot(proc)] += 1;
        self.gens[slot(proc)]
    }

    #[cfg(test)]
    pub(super) fn runs(&self, proc: Proc) -> u64 {
        self.gens[slot(proc)]
    }

    // Asks flea-airdrop doctor unless an answer is fresh, one is in flight, or the radio is up (doctor then reports the lease).
    pub fn ask_doctor(&mut self, now_ms: u64) -> Vec<Act> {
        let fresh = self
            .doctor_at_ms
            .is_some_and(|at| now_ms.saturating_sub(at) < DOCTOR_FRESH_MS);
        if self.program.is_empty() || self.doctor_wait.is_some() || fresh || self.on() {
            return Vec::new();
        }
        self.doctor_gen += 1;
        self.doctor_wait = Some(self.doctor_gen);
        vec![Act::Doctor(
            self.doctor_gen,
            cli::query_argv(&self.program, &["doctor"]),
        )]
    }

    pub fn doctor_done(
        &mut self,
        generation: u64,
        exit_code: i32,
        stdout: &str,
        now_ms: u64,
    ) -> Vec<Act> {
        if self.doctor_wait != Some(generation) {
            return Vec::new();
        }
        self.doctor_wait = None;
        self.doctor_at_ms = Some(now_ms);
        self.adapter = cli::doctor(stdout, exit_code);
        vec![Act::Refresh]
    }

    // Any window browses while the machine's radio is up, whoever holds it.
    pub(super) fn browse(&mut self, now_ms: u64) -> Vec<Act> {
        if self.browsing || self.listen == Listen::Shut || !self.radio_up() {
            return Vec::new();
        }
        self.browsing = true;
        self.browse_at_ms = now_ms;
        let generation = self.next_gen(Proc::Browse);
        vec![Act::Start(
            Proc::Browse,
            generation,
            cli::browse_argv(&self.program),
        )]
    }

    pub fn menu_opened(&mut self, now_ms: u64, seen: &Seen) -> Vec<Act> {
        self.listen = Listen::Open;
        let mut acts = self.look(seen);
        acts.extend(self.ask_doctor(now_ms));
        let failed_late = self
            .browse_failed_ms
            .is_some_and(|at| now_ms.saturating_sub(at) < BROWSE_GAP_MS);
        if !failed_late {
            self.browse_failed_ms = None;
            acts.extend(self.browse(now_ms));
        }
        acts
    }

    // The look a menu open waited for, with the shut-menu count it was asked under: a menu shut meanwhile starts nothing.
    pub(super) fn menu_looked(&mut self, now_ms: u64, seen: &Seen, menus: u64) -> Vec<Act> {
        if self.menus != menus {
            return Vec::new();
        }
        self.menu_opened(now_ms, seen)
    }

    // Nothing browses behind a shut menu; the devices found stay listed until the radio goes down.
    pub fn menu_closed(&mut self) -> Vec<Act> {
        self.listen = Listen::Shut;
        self.menus += 1;
        if !std::mem::take(&mut self.browsing) {
            return Vec::new();
        }
        self.next_gen(Proc::Browse);
        vec![Act::Stop(Proc::Browse)]
    }

    pub(super) fn next_request(&mut self) {
        self.asks += 1;
        self.edit = None;
    }

    // Queue On with the current teardown or wait for a shared-state probe.
    pub(super) fn ask_on(&mut self, folder: &str) {
        self.next_request();
        let folder = Some(folder.to_string());
        if self.stopping() {
            self.again = folder;
            self.on_wait = None;
        } else {
            self.again = None;
            self.on_wait = folder;
        }
    }

    pub fn line(
        &mut self,
        proc: Proc,
        generation: u64,
        text: &str,
        now_ms: u64,
        i18n: &I18n,
    ) -> Vec<Act> {
        if self.is_stopping(proc, generation) {
            self.teardown_line(text);
            return Vec::new();
        }
        if generation != self.gens[slot(proc)] {
            return Vec::new();
        }
        match proc {
            Proc::Radio | Proc::Receive
                if cli::event(text, "failed").is_some_and(|doc| doc.get("id").is_none()) =>
            {
                if let Some((_, reason)) = cli::failure(text) {
                    self.said = reason;
                }
                Vec::new()
            }
            Proc::Radio => self.radio_line(text, now_ms, i18n),
            Proc::Receive => self.received(text, now_ms, i18n),
            Proc::Browse => match cli::browse_line(text) {
                Some(peer)
                    if self.devices.len() < 128
                        && !self.devices.iter().any(|d| d.id == peer.id) =>
                {
                    self.devices.push(peer);
                    vec![Act::Refresh]
                }
                _ => Vec::new(),
            },
        }
    }

    pub fn ended(
        &mut self,
        proc: Proc,
        generation: u64,
        exit_code: i32,
        now_ms: u64,
        i18n: &I18n,
    ) -> Vec<Act> {
        if self.is_stopping(proc, generation) {
            return self.stop_ended(proc, i18n);
        }
        if generation != self.gens[slot(proc)] {
            return Vec::new();
        }
        match proc {
            // The radio never came up or went down early; only its lease ending on time is quiet.
            Proc::Radio => self.stopped(proc, self.radio_failed(exit_code), i18n),
            // Nothing receives once the receiver exits, so the radio goes down too; only a failure says a sentence.
            Proc::Receive => self.stopped(
                proc,
                exit_code != 0 && exit_code != cli::TIMEOUT_EXPIRED,
                i18n,
            ),
            // A browse that ran its seconds listens again; one that failed or ended early waits for a later menu open.
            Proc::Browse => {
                self.browsing = false;
                let whole = now_ms.saturating_sub(self.browse_at_ms) >= cli::BROWSE_SECS * 1_000;
                if exit_code == 0 && whole {
                    if self.listen == Listen::Once {
                        self.listen = Listen::Shut;
                        return Vec::new();
                    }
                    self.browse(now_ms)
                } else {
                    self.browse_failed_ms = Some(now_ms);
                    Vec::new()
                }
            }
        }
    }

    // A long run that exited takes AirDrop down with it, and a failure says the CLI's reason.
    fn stopped(&mut self, exited: Proc, failed: bool, i18n: &I18n) -> Vec<Act> {
        let mut acts = self.turn_off();
        acts.retain(|act| *act != Act::Stop(exited));
        if failed {
            acts.insert(0, Act::Say(cli::radio_failed(i18n, &self.said), true));
        }
        acts.extend(self.stop_ended(exited, i18n));
        acts
    }

    // A device leaf chosen: the backend runs the send as a job; nothing goes out while the radio is down.
    pub fn send(&mut self, wire: &dyn Wire, peer: &str, paths: &[String], i18n: &I18n) -> Vec<Act> {
        let stale = vec![Act::Say(i18n.tr("send.providers.menu_stale"), true)];
        let Some(name) = self
            .devices
            .iter()
            .find(|d| d.id == peer)
            .map(|d| d.name.clone())
        else {
            return stale;
        };
        if !self.radio_up() || paths.is_empty() {
            return stale;
        }
        self.next += 1;
        // A pane whose backend is gone cannot run the job, so its menu is out of date.
        if !wire.send(cli::send_line(self.next, peer, &name, paths)) {
            return stale;
        }
        let said = cli::sending(i18n, &name, paths);
        self.sends.push((self.next, name));
        vec![Act::Say(said, false)]
    }

    // One backend line; only this window's own sends answer.
    pub fn backend_line(&mut self, text: &str, i18n: &I18n) -> Vec<Act> {
        let Some((id, code, reason)) = cli::sent(text) else {
            return Vec::new();
        };
        let Some(at) = self.sends.iter().position(|(request, _)| *request == id) else {
            return Vec::new();
        };
        let (_, peer) = self.sends.remove(at);
        cli::sent_said(i18n, &peer, &code, &reason)
            .map_or_else(Vec::new, |said| vec![Act::Say(said, code != "delivered")])
    }
}

#[path = "airdrop_machine.rs"]
mod machine;
use machine::Listen;

#[path = "airdrop_receive_settings.rs"]
mod receive_settings;

#[cfg(test)]
#[path = "airdrop_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "airdrop_machine_tests.rs"]
mod machine_tests;
