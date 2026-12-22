use super::{launch_portal, portal, timed_out, ReportState, State, SETTLE};
use crate::presentation::{
    face,
    source::{Inputs, Sources, Stamps, INPUT_COUNT, REQUIRED_COUNT},
    wake::{self, Signal},
};
use async_channel::{Receiver, Sender};
use flea::desktop_theme::PortalAppearance;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

pub(super) struct Worker {
    pub state: Arc<Mutex<State>>,
    pub sources: Sources,
    pub seen: Stamps,
    pub inputs: Inputs,
    pub reported: [ReportState; INPUT_COUNT],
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
    links: &[std::path::PathBuf],
    tick: Duration,
    sender: &Sender<Signal>,
) -> Option<crate::dirwake::DirWake> {
    wake::start(sources.dirs(links), tick, sender.clone())
        .map_err(|error| sources.diagnostics.presentation("wake", error))
        .ok()
}

impl Worker {
    pub(super) fn read_inputs(
        &mut self,
        stamps: &Stamps,
        report_required: impl FnOnce(std::io::Error),
        mut report_optional: impl FnMut(&Path, std::io::Error),
    ) -> Option<(Inputs, bool)> {
        let required = match self.sources.read_required() {
            Ok(inputs) => inputs,
            Err(failure) => {
                self.reported[..failure.at].fill(ReportState::Clean);
                self.reported[failure.at]
                    .fail(stamps.files[failure.at], || report_required(failure.error));
                return None;
            }
        };
        self.reported[..REQUIRED_COUNT].fill(ReportState::Clean);
        let mut read = [false; INPUT_COUNT];
        let optional = self.sources.read_optional(|at, path, error| {
            read[at] = true;
            self.reported[at].fail(stamps.files[at], || report_optional(path, error));
        });
        for (reported, failed) in self.reported[REQUIRED_COUNT..]
            .iter_mut()
            .zip(&read[REQUIRED_COUNT..])
        {
            if !failed {
                *reported = ReportState::Clean;
            }
        }
        Some((
            Inputs {
                required,
                optional: optional.inputs,
                fontconfig: stamps.fontconfig.clone(),
            },
            optional.had_failure,
        ))
    }

    pub fn run(mut self, report_input_error: impl Fn(std::io::Error)) {
        let mut applied = self.appearance;
        let mut watched_links = self.seen.fontconfig.links.clone();
        // Catch changes before the watch armed and restat immediately after a race during settle.
        let mut again = !self.retry;
        let mut resolve_again = false;
        let mut backoff = crate::backoff::Backoff::new(self.tick);
        loop {
            let event = if std::mem::take(&mut again) {
                false
            } else {
                let wake = if self.retry {
                    wake::waited(&self.stopping, self.tick, true, &mut self.appearance)
                } else if self.watching.is_none() {
                    let wait = backoff.wait();
                    backoff.grow();
                    wake::waited(&self.stopping, wait, true, &mut self.appearance)
                } else {
                    wake::wait_for_change(&self.stopping, &mut self.appearance)
                };
                let Some(event) = wake else {
                    return;
                };
                event
            };
            let omarchy = self.sources.omarchy_dir();
            let desktop_changed = omarchy != self.omarchy;
            let stamps = self.sources.stamps();
            if desktop_changed || stamps.fontconfig.links != watched_links {
                watched_links.clone_from(&stamps.fontconfig.links);
                self.watching = watch_files(&self.sources, &watched_links, self.tick, &self.sender);
            }
            if desktop_changed {
                self.omarchy = omarchy;
                (self.portal, self.appearance, _) = launch_portal(&self.sources, &self.sender);
                resolve_again = true;
            }
            if desktop_changed || stamps != self.seen {
                backoff.reset();
                if let Some(watching) = &self.watching {
                    watching.found_change();
                }
            }
            // A directory wake can come from an entry beyond the scan limit.
            resolve_again |= event && stamps.fontconfig.overflow;
            if stamps == self.seen && !self.retry && !resolve_again && self.appearance == applied {
                continue;
            }
            let Some(event) = wake::waited(&self.stopping, SETTLE, false, &mut self.appearance)
            else {
                return;
            };
            resolve_again |= event && stamps.fontconfig.overflow;
            if self.sources.stamps() != stamps {
                again = true;
                continue;
            }
            if self.omarchy {
                self.appearance = None;
            }
            let patient = std::mem::take(&mut self.retry);
            let forced = std::mem::take(&mut resolve_again);
            let diagnostics = self.sources.diagnostics.clone();
            let (changed, optional_failed) =
                match self.read_inputs(&stamps, &report_input_error, |path, error| {
                    diagnostics.presentation("input", format_args!("{}: {error}", path.display()))
                }) {
                    Some(read) => read,
                    // The patient retry can use the previous font inputs if reading failed.
                    None if patient => (self.inputs.clone(), false),
                    None => {
                        self.sources
                            .report_fontconfig_overflow(stamps.fontconfig.overflow);
                        self.seen = stamps;
                        continue;
                    }
                };
            if changed == self.inputs && !patient && !forced && self.appearance == applied {
                self.seen = stamps;
                continue;
            }
            let family = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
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
                diagnostics.presentation("font probe", error);
            }
            if self.sources.stamps() != stamps || self.sources.omarchy_dir() != self.omarchy {
                resolve_again = true;
                again = true;
                continue;
            }
            self.seen = stamps;
            self.inputs = changed;
            applied = self.appearance;
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !snapshot.parsed.0 && state.current.parsed.0 {
                if self.omarchy {
                    continue;
                }
                // An unreadable file can keep the last palette while independent inputs update.
                if optional_failed {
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
