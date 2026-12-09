use super::{launch_portal, log, portal, timed_out, State, SETTLE};
use crate::presentation::{
    face,
    source::{Inputs, Sources, Stamps, INPUT_COUNT},
    wake::{self, Signal},
};
use async_channel::{Receiver, Sender};
use flea::desktop_theme::PortalAppearance;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct Worker {
    pub state: Arc<Mutex<State>>,
    pub sources: Sources,
    pub seen: Stamps,
    pub inputs: Inputs,
    pub reported: [Option<crate::presentation::source::Stamp>; INPUT_COUNT],
    pub retry: bool,
    pub appearance: Option<PortalAppearance>,
    pub portal: Option<portal::Worker>,
    pub omarchy: bool,
    pub watching: Option<crate::dirwake::DirWake>,
    pub tick: Duration,
    pub stopping: Receiver<Signal>,
    pub sender: Sender<Signal>,
}

pub(super) fn watch_files(
    sources: &Sources,
    tick: Duration,
    sender: &Sender<Signal>,
) -> Option<crate::dirwake::DirWake> {
    wake::start(sources.dirs(), tick, sender.clone())
        .map_err(|error| log("wake", error))
        .ok()
}

impl Worker {
    pub fn run(mut self, report_input_error: impl Fn(std::io::Error)) {
        let mut applied = self.appearance;
        // Catch changes before the watch armed and restat immediately after a race during settle.
        let mut again = !self.retry
            || self.sources.stamps() != self.seen
            || self.sources.omarchy_dir() != self.omarchy;
        let mut resolve_again = false;
        loop {
            if !std::mem::take(&mut again) {
                let ready = if self.retry || self.watching.is_none() {
                    wake::waited(&self.stopping, self.tick, true, &mut self.appearance)
                } else {
                    wake::wait_for_change(&self.stopping, &mut self.appearance)
                };
                if !ready {
                    return;
                }
            }
            let omarchy = self.sources.omarchy_dir();
            if omarchy != self.omarchy {
                self.omarchy = omarchy;
                self.watching = watch_files(&self.sources, self.tick, &self.sender);
                (self.portal, self.appearance, _) = launch_portal(&self.sources, &self.sender);
                resolve_again = true;
            }
            let stamps = self.sources.stamps();
            if stamps == self.seen && !self.retry && !resolve_again && self.appearance == applied {
                continue;
            }
            if !wake::waited(&self.stopping, SETTLE, false, &mut self.appearance) {
                return;
            }
            if self.sources.stamps() != stamps {
                again = true;
                continue;
            }
            if self.omarchy {
                self.appearance = None;
            }
            self.seen = stamps;
            let patient = std::mem::take(&mut self.retry);
            let forced = std::mem::take(&mut resolve_again);
            let mut failed = [None; INPUT_COUNT];
            let changed = match self.sources.read(|at, path, error| {
                failed[at] = Some(stamps[at]);
                if failed[at] != self.reported[at] {
                    log("input", format_args!("{}: {error}", path.display()));
                    self.reported[at] = failed[at];
                }
            }) {
                Ok(changed) => {
                    self.reported = failed;
                    changed
                }
                Err(error) => {
                    report_input_error(error);
                    // The patient retry can use the previous font inputs if reading failed.
                    if !patient {
                        continue;
                    }
                    self.inputs.clone()
                }
            };
            if changed == self.inputs && !patient && !forced && self.appearance == applied {
                continue;
            }
            let family = self
                .state
                .lock()
                .expect("presentation subscribers")
                .current
                .fonts
                .family
                .clone();
            let deadline = if patient { face::PATIENT } else { face::LAUNCH };
            let (mut snapshot, probe) = self.sources.resolve_with(
                &changed,
                &family,
                self.appearance,
                face::fc_match,
                deadline,
            );
            self.retry = !patient && timed_out(&probe);
            if let Some(error) = probe {
                log("font probe", error);
            }
            if self.sources.stamps() != stamps || self.sources.omarchy_dir() != self.omarchy {
                resolve_again = true;
                again = true;
                continue;
            }
            self.inputs = changed;
            applied = self.appearance;
            let mut state = self.state.lock().expect("presentation subscribers");
            if !snapshot.parsed.0 && state.current.parsed.0 {
                if self.omarchy {
                    continue;
                }
                // An unreadable file can keep the last palette while independent inputs update.
                if failed.iter().any(Option::is_some) {
                    snapshot.theme = crate::palette::Theme {
                        glass: snapshot.theme.glass,
                        ..state.current.theme
                    };
                    snapshot.parsed = state.current.parsed;
                }
            }
            state.publish(snapshot);
        }
    }
}
