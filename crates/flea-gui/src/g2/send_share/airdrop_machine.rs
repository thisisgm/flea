//! The machine's AirDrop as one window sees it: its own radio or another window's, and what the receiver saved.
use super::{cli, Act, AirDrop, Proc, Radio, RadioStart, Seen, Teardown, RECEIVED_GROUP_MS};
use flea::i18n::I18n;
use flea::ui_logic_context_menus::build::Peer;
use flea::ui_logic_send_share::airdrop::{Adapter, Readiness};
use flea::ui_logic_send_share::airdrop_ask::{self, Heard};

// Who waits for devices: nobody, the command palette for one browse, or a drawn menu for as long as it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Listen {
    #[default]
    Shut,
    Once,
    Open,
}

impl AirDrop {
    /// The command palette hears one browse out; it never keeps the radio listening while it stays open.
    pub(in crate::g2::send_share) fn listen_once(&mut self) {
        if self.listen == Listen::Open {
            self.listen = Listen::Once;
        }
    }

    pub(super) fn radio_line(&mut self, text: &str, now_ms: u64, i18n: &I18n) -> Vec<Act> {
        if let Some(reason) = cli::radio_end(text) {
            let failed = !matches!(reason.as_str(), "expired" | "released" | "cancelled");
            let mut acts = self.radio_down();
            if failed {
                acts.insert(0, Act::Say(cli::radio_failed(i18n, &reason), true));
            }
            return acts;
        }
        if self.radio != Radio::Starting || !cli::radio_is_up(text) {
            return Vec::new();
        }
        self.radio = Radio::On;
        self.shared
            .publish(Radio::On, &self.adapter.card, &self.folder, self.audience);
        let generation = self.next_gen(Proc::Receive);
        let mut acts = vec![Act::Start(
            Proc::Receive,
            generation,
            cli::receive_argv(&self.program, &self.folder, self.audience),
        )];
        acts.extend(self.browse(now_ms));
        acts.push(Act::Refresh);
        acts
    }

    pub(super) fn radio_failed(&self, exit_code: i32) -> bool {
        self.radio == Radio::Starting || exit_code != 0
    }

    // Receiving set to Off, the plugin switched off or a run that exited: every run stops and Wi-Fi comes back.
    pub fn turn_off(&mut self) -> Vec<Act> {
        self.again = None;
        self.start = RadioStart::Normal;
        self.queries.generation += 1;
        let receiving = self.external_receiver();
        self.forget_live();
        self.next_request();
        let waited = self.on_wait.take().is_some();
        if self.radio == Radio::Off {
            let mut acts = self.stop_elsewhere(waited);
            if receiving && !acts.contains(&Act::AskStop) {
                self.teardown = Teardown::External;
                acts.extend(self.quiet());
                acts.extend([Act::StopReceiver, Act::Refresh]);
            }
            return acts;
        }
        let mut acts = self.radio_down();
        acts.insert(0, Act::Stop(Proc::Radio));
        acts
    }

    // What the last status said was up is no longer known; the next menu open reads it again.
    fn forget_live(&mut self) -> bool {
        self.status.as_mut().is_some_and(|status| {
            let radio_on = std::mem::take(&mut status.radio_on);
            std::mem::take(&mut status.receiving) || radio_on
        })
    }

    pub(super) fn radio_down(&mut self) -> Vec<Act> {
        self.queries.generation += 1;
        self.forget_live();
        self.shared.mark_stopping();
        self.teardown = Teardown::Owned {
            pending: [
                Some(self.gens[super::slot(Proc::Radio)]),
                (self.radio == Radio::On).then_some(self.gens[super::slot(Proc::Receive)]),
            ],
            error: String::new(),
        };
        self.radio = Radio::Off;
        self.browsing = false;
        self.devices.clear();
        for proc in Proc::ALL {
            self.next_gen(proc);
        }
        vec![
            Act::Stop(Proc::Receive),
            Act::Stop(Proc::Browse),
            Act::Refresh,
        ]
    }

    // Turn On AirDrop, or Receiving set to Everyone for 10 Minutes: the radio first, the receiver once awdl0 is up.
    pub fn turn_on(&mut self, folder: &str, i18n: &I18n, seen: &Seen) -> Vec<Act> {
        if self.radio != Radio::Off {
            return Vec::new();
        }
        if self.stopping() {
            return self.retry_later(folder, seen);
        }
        // The machine has one radio: one another window holds shows on here.
        if seen.stopping {
            return self.retry_later(folder, seen);
        }
        let mut acts = self.look(seen);
        if self.elsewhere != Radio::Off || self.external_receiver() {
            acts.push(Act::Refresh);
            return acts;
        }
        if self.program.is_empty() || !self.adapter.ready() {
            acts.extend([
                Act::Say(i18n.tr("send.providers.menu_stale"), true),
                Act::Refresh,
            ]);
            return acts;
        }
        // The lock comes from the look before this On, or from this window's own radio that just went down.
        if !self.shared.adopt(&self.adapter.card, folder, self.audience) {
            acts.extend(self.retry_later(folder, seen));
            return acts;
        }
        self.radio = Radio::Starting;
        self.folder = folder.to_string();
        self.said.clear();
        let generation = self.next_gen(Proc::Radio);
        let mut argv = cli::radio_argv(&self.program);
        if std::mem::take(&mut self.start) == RadioStart::Restart {
            argv.push("--retry-busy".into());
        }
        acts.extend([Act::Start(Proc::Radio, generation, argv), Act::Refresh]);
        acts
    }

    // A look before Receiving On also takes the machine's lock, off the window's thread, when this window would start the radio.
    pub(in super::super) fn claims(&self) -> bool {
        let start = self.radio == Radio::Off && !self.stopping();
        start && !self.program.is_empty() && self.adapter.ready() && self.shared.machine_wide()
    }

    // A Receiving On waits for the machine's radio to come free, and the watch tries it again each second.
    pub(in super::super) fn waits(&self) -> bool {
        self.again.is_some()
    }

    // Reads another window's radio; one that went down takes this window's browse and devices with it.
    pub fn look(&mut self, seen: &Seen) -> Vec<Act> {
        if self.radio != Radio::Off {
            return Vec::new();
        }
        let (radio, card) = (seen.radio, seen.card.clone());
        // The owner's doctor said ready before it took the radio, and doctor reads the lease while it is up.
        if radio != Radio::Off && !self.adapter.ready() {
            self.adapter = Adapter {
                readiness: Readiness::Ready,
                card,
            };
        }
        let audience = seen.audience.filter(|_| radio != Radio::Off);
        let previous_audience = std::mem::replace(&mut self.elsewhere_audience, audience);
        let previous_radio = std::mem::replace(&mut self.elsewhere, radio);
        let folder = (radio == Radio::On && !seen.stopping && !seen.folder.is_empty())
            .then_some(&seen.folder);
        let folder_changed = self.elsewhere_folder.as_ref() != folder;
        if folder_changed {
            self.elsewhere_folder = folder.cloned();
        }
        let cleared_live = (seen.stopping || (previous_radio != Radio::Off && radio == Radio::Off))
            && self.forget_live();
        let changed = previous_radio == Radio::On && (folder_changed || radio == Radio::Off);
        let mut acts = Vec::new();
        if self.queries.reconcile(changed, seen) {
            acts.push(Act::ReconcileFolder);
        }
        if previous_radio != radio && radio != Radio::On {
            acts.extend(self.quiet());
        }
        if previous_radio != radio
            || previous_audience != audience
            || folder_changed
            || cleared_live
        {
            acts.push(Act::Refresh);
        }
        acts
    }

    pub(in super::super) fn quiet(&mut self) -> Vec<Act> {
        self.devices.clear();
        if !std::mem::take(&mut self.browsing) {
            return Vec::new();
        }
        self.next_gen(Proc::Browse);
        vec![Act::Stop(Proc::Browse)]
    }

    // Receiving set to Off in a window that does not own the radio: the owner is asked, and stops it within a second.
    pub(super) fn stop_elsewhere(&mut self, waited: bool) -> Vec<Act> {
        if self.elsewhere == Radio::Off && !waited {
            return Vec::new();
        }
        if self.elsewhere == Radio::On && !self.queries.reading {
            self.queries.reconcile_saved = true;
        }
        self.elsewhere = Radio::Off;
        self.elsewhere_audience = None;
        self.elsewhere_folder = None;
        let mut acts = vec![Act::AskStop];
        acts.extend(self.quiet());
        acts.push(Act::Refresh);
        acts
    }

    // True once when a watch should start: the radio is up or waited for, and other windows can see or stop it.
    pub fn watch(&mut self) -> bool {
        if self.watching
            || !(self.on() || self.again.is_some() || self.queries.reconcile_saved)
            || !self.shared.machine_wide()
        {
            return false;
        }
        self.watching = true;
        true
    }

    // Once a second: the owner answers a stop asked elsewhere, a reader follows the owner; false when nothing is left.
    pub fn tick(&mut self, now_ms: u64, i18n: &I18n, seen: &Seen) -> (Vec<Act>, bool) {
        if let Some(folder) = self.again.take() {
            return (self.turn_on(&folder, i18n, seen), true);
        }
        if self.radio != Radio::Off {
            let mut acts = if self.shared.stop_asked(seen) {
                self.turn_off()
            } else {
                Vec::new()
            };
            if self.radio != Radio::Off && std::mem::take(&mut self.queries.reconcile_saved) {
                acts.push(Act::ReconcileFolder);
            }
            return (acts, true);
        }
        let mut acts = self.look(seen);
        // A reader's open menu lists devices once the owner's radio is up, unless its last browse failed.
        if self.browse_failed_ms.is_none() {
            acts.extend(self.browse(now_ms));
        }
        self.watching = self.on() || seen.stopping || self.queries.reconcile_saved;
        (acts, self.watching)
    }

    pub(in super::super) fn transitioning(&self) -> bool {
        self.stopping() || self.requested_on()
    }

    pub(in super::super) fn requested_on(&self) -> bool {
        self.again.is_some() || self.on_wait.is_some()
    }

    pub(super) fn stopping(&self) -> bool {
        !matches!(self.teardown, Teardown::Idle)
    }

    pub(super) fn is_stopping(&self, proc: Proc, generation: u64) -> bool {
        matches!(
            &self.teardown,
            Teardown::Owned { pending, .. }
                if pending.get(super::slot(proc)) == Some(&Some(generation))
        )
    }

    pub(super) fn teardown_line(&mut self, text: &str) {
        if let Teardown::Owned { error, .. } = &mut self.teardown
            && cli::event(text, "failed").is_some_and(|doc| doc.get("id").is_none())
            && let Some((_, reason)) = cli::failure(text)
        {
            *error = reason;
        }
    }

    pub(super) fn stop_ended(&mut self, proc: Proc, i18n: &I18n) -> Vec<Act> {
        let Teardown::Owned { pending, error } = &mut self.teardown else {
            return Vec::new();
        };
        pending[super::slot(proc)] = None;
        if pending.iter().any(Option::is_some) {
            return Vec::new();
        }
        let error = std::mem::take(error);
        self.finish_teardown();
        let mut acts = if error.is_empty() {
            Vec::new()
        } else {
            vec![Act::Say(cli::radio_failed(i18n, &error), true)]
        };
        if let Some(folder) = self.again.take() {
            self.shared.hand_over();
            acts.extend(self.turn_on(&folder, i18n, &Seen::default()));
        } else {
            self.shared.release();
            acts.push(Act::Refresh);
        }
        acts
    }

    fn finish_teardown(&mut self) {
        self.teardown = Teardown::Idle;
        self.teardown_epoch = self.teardown_epoch.wrapping_add(1);
        self.queries.generation = self.queries.generation.wrapping_add(1);
    }

    pub(in super::super) fn external_stopped(&mut self, ok: bool) -> Option<String> {
        if ok {
            self.finish_teardown();
            return self.again.take();
        }
        self.teardown = Teardown::Idle;
        self.again = None;
        self.on_wait = None;
        self.next_request();
        None
    }

    // Receiving On while the machine's radio is still going down waits, and the watch tries again each second.
    pub(super) fn retry_later(&mut self, folder: &str, seen: &Seen) -> Vec<Act> {
        let mut acts = self.look(seen);
        self.again = Some(folder.to_string());
        acts.push(Act::Refresh);
        acts
    }

    // One line the receiver printed after Accept: a saved file, a link (shown, never opened) or a failure.
    pub(super) fn received(&mut self, text: &str, now_ms: u64, i18n: &I18n) -> Vec<Act> {
        let mut acts = Vec::new();
        for heard in airdrop_ask::heard(text) {
            let mut count = 1;
            if let Heard::File(_) = &heard {
                let earlier = self
                    .received
                    .take()
                    .filter(|(at, _)| now_ms.saturating_sub(*at) < RECEIVED_GROUP_MS);
                count += earlier.map_or(0, |(_, n)| n);
                self.received = Some((now_ms, count));
            }
            let (said, error) = airdrop_ask::heard_said(i18n, &heard, count);
            acts.push(Act::Say(said, error));
        }
        acts
    }

    // The flyout's devices in the order they answered, each with its phone mark.
    pub fn devices(&self) -> Vec<(Peer, bool)> {
        self.devices
            .iter()
            .map(|d| {
                (
                    Peer {
                        id: d.id.clone(),
                        label: d.name.clone(),
                    },
                    d.phone,
                )
            })
            .collect()
    }
}
