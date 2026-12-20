//! Peer snapshots belong to the menu that requested them, one CLI status process per pane.
use super::{
    seams::{Action, RunKind},
    ProviderSend,
};
use flea::i18n::I18n;
use flea::ui_logic_send_share::{flux, providers::Role, share, taildrop};

#[derive(Default)]
pub(super) struct Picker {
    pub(super) status: flux::Status,
    generation: u64,
    running: Option<u64>,
    waiting: bool,
}

impl Picker {
    pub(super) fn checking(&self) -> bool {
        self.waiting || self.running == Some(self.generation)
    }

    pub(super) fn clear(&mut self) {
        self.generation += 1;
        self.status = flux::Status::default();
        self.waiting = false;
    }
}

pub(super) const SEND_TIMEOUT_SECS: usize = 120;

pub(super) fn argv(program: &str, args: impl IntoIterator<Item = String>) -> Vec<String> {
    std::iter::once(program.to_owned()).chain(args).collect()
}

impl ProviderSend {
    pub(super) fn refresh_flux(&mut self) -> Option<Action> {
        self.flux.clear();
        if !self.row_on(Role::Flux) {
            return None;
        }
        if self.flux.running.is_some() {
            self.flux.waiting = true;
            return None;
        }
        let generation = self.flux.generation;
        self.flux.running = Some(generation);
        let argv = argv(
            &self.facts.flux_command,
            flux::STATUS_ARGS.map(String::from),
        );
        Some(Action::Run(RunKind::FluxStatus(generation), argv))
    }

    pub(super) fn flux_done(
        &mut self,
        generation: u64,
        snapshot: flux::Status,
    ) -> Option<Vec<Action>> {
        if self.flux.running != Some(generation) {
            return None;
        }
        self.flux.running = None;
        if self.flux.waiting {
            return Some(self.refresh_flux().into_iter().collect());
        }
        if generation != self.flux.generation || !self.row_on(Role::Flux) {
            return None;
        }
        self.flux.status = snapshot;
        self.builds.set(self.builds.get() + 1);
        Some(Vec::new())
    }

    pub(super) fn send_flux(&self, peer_id: &str, paths: &[String], i18n: &I18n) -> Vec<Action> {
        let refuse = |key| vec![Action::Say(i18n.tr(key), true)];
        if !self.row_on(Role::Flux) || self.flux.checking() {
            return refuse("send.providers.menu_stale");
        }
        let Some(peer) = self
            .flux
            .status
            .peers
            .iter()
            .find(|peer| peer.id == peer_id)
        else {
            let code = &self.flux.status.code;
            return refuse(if code.is_empty() {
                "send.providers.menu_stale"
            } else {
                share::flux_status_key(code)
            });
        };
        let Some(args) = flux::send_args(&peer.id, paths) else {
            return refuse("send.providers.flux_invalid_selection");
        };
        let label = taildrop::label_or_unknown(i18n, &peer.display_label());
        vec![
            Action::Say(share::flux_sending(i18n, &label), false),
            Action::Run(
                RunKind::FluxSend(label),
                argv(&self.facts.flux_command, args),
            ),
        ]
    }
}

pub(super) fn status(stdout: &str, code: i32, stderr: &str) -> flux::Status {
    if code == 124 || super::dropbox_status::killed(code) {
        return flux::Status {
            code: "timeout".into(),
            ..flux::Status::default()
        };
    }
    flux::status(stdout, code, stderr)
}

#[cfg(test)]
#[path = "flux_tests.rs"]
mod tests;
