//! Receiving settings from the local run, a shared owner or the standalone receiver.
use super::{cli, AirDrop, Radio, Seen, Teardown};
use flea::ui_logic_plugin_settings::airdrop::Page;

impl AirDrop {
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

    // Receiving is on or coming on; a radio that is merely up does not count.
    pub fn on(&self) -> bool {
        self.machine() != Radio::Off
    }

    // awdl0 is up with no window and no receiver behind it, as when another program runs it.
    pub(in super::super) fn idle_radio(&self) -> bool {
        self.machine() == Radio::Off
            && !self.stopping()
            && self.status.as_ref().is_some_and(|status| status.radio_on)
    }

    // Nothing watches an idle radio, so what an earlier menu read may be over: each opening waits for a status asked after it.
    pub(in super::super) fn forget_idle(&mut self) {
        self.queries.generation += 1;
        if let Some(status) = &mut self.status {
            status.radio_on = false;
        }
    }

    // The menu offers devices instead of Turn On AirDrop.
    pub fn sendable(&self) -> bool {
        self.on() || self.idle_radio()
    }

    // A browse and a send have a radio to run on now.
    pub(super) fn radio_up(&self) -> bool {
        self.machine() == Radio::On || self.idle_radio()
    }

    // The menu row shows while this window's doctor said ready or the machine's radio is up.
    pub fn ready(&self) -> bool {
        self.adapter.ready() || self.elsewhere != Radio::Off || self.sendable()
    }

    pub(in super::super) fn observe_receiver(&mut self, seen: &Seen, live: Option<cli::Status>) {
        if !self.transitioning()
            && let Some(mut live) = live
        {
            live.receiving &= !seen.has_owner();
            if let Some(status) = &mut self.status {
                status.receiving = live.receiving;
                if live.receiving {
                    status.audience = live.audience;
                    status.dir = live.dir;
                }
            } else {
                self.status = Some(live);
            }
        }
    }

    pub(in super::super) fn receive_settings(
        &self,
        seen: &Seen,
        live: Option<&cli::Status>,
    ) -> (Option<&'static str>, Option<String>) {
        let live = live.filter(|s| s.receiving);
        if self.radio != Radio::Off || self.requested_on() {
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
        if self.stopping() || seen.stopping {
            return (None, None);
        }
        (live.map(|s| s.audience), live.map(|s| s.dir.clone()))
    }

    pub fn page(&self, folder: &str, shown_as: &str) -> Page {
        Page {
            receiving: self.on() || self.again.is_some(),
            audience: (self.radio != Radio::Off)
                .then_some(self.audience)
                .flatten()
                .or(self.elsewhere_audience)
                .or_else(|| self.status.as_ref().map(|s| s.audience))
                .unwrap_or("everyone"),
            folder: if (self.radio != Radio::Off || matches!(self.teardown, Teardown::Owned { .. }))
                && !self.folder.is_empty()
            {
                self.folder.clone()
            } else if let Some(folder) = &self.elsewhere_folder {
                folder.clone()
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
