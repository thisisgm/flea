//! The machine's AirDrop as one window sees it: its own radio or another window's, and what the receiver saved.
use super::{cli, Act, AirDrop, Proc, Radio, RadioStart, Seen, Teardown, RECEIVED_GROUP_MS};
use flea::i18n::I18n;
use flea::ui_logic_context_menus::build::Peer;
use flea::ui_logic_plugin_settings::airdrop::Page;
use flea::ui_logic_send_share::airdrop::{Adapter, Readiness};
use flea::ui_logic_send_share::airdrop_ask::{self, Heard};

impl AirDrop {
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
        if let Some(status) = &mut self.status {
            status.receiving = false;
        }
        self.asks += 1;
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

    pub(super) fn radio_down(&mut self) -> Vec<Act> {
        self.queries.generation += 1;
        if let Some(status) = &mut self.status {
            status.receiving = false;
        }
        self.shared.withdraw();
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

    // The radio the machine has up: this window's own, else the one another window holds.
    pub(super) fn machine(&self) -> Radio {
        if self.radio != Radio::Off {
            self.radio
        } else if self.external_receiver() {
            Radio::On
        } else {
            self.elsewhere
        }
    }

    pub(in super::super) fn external_receiver(&self) -> bool {
        self.radio == Radio::Off
            && !self.stopping()
            && self.elsewhere == Radio::Off
            && self.status.as_ref().is_some_and(|status| status.receiving)
    }

    pub fn on(&self) -> bool {
        self.machine() != Radio::Off
    }

    // The menu row shows while this window's doctor said ready or another window's radio is up.
    pub fn ready(&self) -> bool {
        self.adapter.ready() || self.elsewhere != Radio::Off || self.external_receiver()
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
        if std::mem::replace(&mut self.elsewhere, radio) == radio {
            return Vec::new();
        }
        let mut acts = Vec::new();
        if radio != Radio::On {
            acts.extend(self.quiet());
        }
        acts.push(Act::Refresh);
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
        self.elsewhere = Radio::Off;
        let mut acts = vec![Act::AskStop];
        acts.extend(self.quiet());
        acts.push(Act::Refresh);
        acts
    }

    // True once when a watch should start: the radio is up or waited for, and other windows can see or stop it.
    pub fn watch(&mut self) -> bool {
        if self.watching || !(self.on() || self.again.is_some()) || !self.shared.machine_wide() {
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
            let acts = if self.shared.stop_asked(seen) {
                self.turn_off()
            } else {
                Vec::new()
            };
            return (acts, true);
        }
        let mut acts = self.look(seen);
        // A reader's open menu lists devices once the owner's radio is up, unless its last browse failed.
        if self.browse_failed_ms.is_none() {
            acts.extend(self.browse(now_ms));
        }
        self.watching = self.on();
        (acts, self.watching)
    }

    pub(in super::super) fn transitioning(&self) -> bool {
        self.stopping() || self.again.is_some() || self.on_wait.is_some()
    }

    fn stopping(&self) -> bool {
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
        self.teardown = Teardown::Idle;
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
        }
        acts
    }

    pub(in super::super) fn external_stopped(&mut self, ok: bool) -> Option<String> {
        self.teardown = Teardown::Idle;
        let again = self.again.take();
        if !ok {
            self.on_wait = None;
            self.asks += 1;
        }
        again.filter(|_| ok)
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

    pub(in super::super) fn receive_settings(
        &self,
        seen: &Seen,
        live: Option<&cli::Status>,
    ) -> (Option<&'static str>, Option<String>) {
        let live = live.filter(|s| s.receiving);
        if self.radio != Radio::Off || self.transitioning() {
            let folder = self
                .on_wait
                .as_ref()
                .or(self.again.as_ref())
                .unwrap_or(&self.folder);
            let audience = self
                .audience
                .or_else(|| live.filter(|_| self.radio == Radio::On).map(|s| s.audience));
            return (audience, (!folder.is_empty()).then(|| folder.clone()));
        }
        if seen.radio != Radio::Off {
            let audience = seen.audience.or(live.map(|s| s.audience));
            return (
                audience,
                (!seen.folder.is_empty()).then(|| seen.folder.clone()),
            );
        }
        (live.map(|s| s.audience), live.map(|s| s.dir.clone()))
    }

    pub fn page(&self, folder: &str, shown_as: &str) -> Page {
        Page {
            receiving: self.on() || self.again.is_some(),
            audience: (self.radio != Radio::Off)
                .then_some(self.audience)
                .flatten()
                .or_else(|| self.status.as_ref().map(|s| s.audience))
                .unwrap_or("everyone"),
            folder: if (self.radio != Radio::Off || matches!(self.teardown, Teardown::Owned { .. }))
                && !self.folder.is_empty()
            {
                self.folder.clone()
            } else {
                self.status
                    .as_ref()
                    .filter(|s| s.receiving && s.dir.starts_with('/'))
                    .map_or_else(|| folder.into(), |s| s.dir.clone())
            },
            shown_as: self
                .status
                .as_ref()
                .map_or(shown_as, |s| s.name.as_str())
                .into(),
            adapter: self.adapter.clone(),
        }
    }
}
