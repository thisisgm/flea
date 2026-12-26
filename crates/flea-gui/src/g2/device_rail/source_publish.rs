//! Startup ordering for the device source and the plugin sections below it.
use super::*;
use flea::ui_logic_device_rail::mounts::rail_groups_ready;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NetworkDiscovery {
    Pending,
    Seeded,
    Listed,
}

impl Source {
    /// NETWORK stays ahead of DEVICES, including when its source finishes after the devices did.
    pub fn set_network(&mut self, snapshot: NetworkSnapshot, cx: &mut Context<Self>) {
        self.network = snapshot;
        self.publish(cx);
    }

    pub(crate) fn network_discovery(
        &mut self,
        discovery: NetworkDiscovery,
        cx: &mut Context<Self>,
    ) {
        if self.network_discovery != discovery {
            // Before the first picture the window says that a list is still to come.
            if self.network_discovery == NetworkDiscovery::Listed {
                self.plugins_ready = false;
            }
            self.network_discovery = discovery;
            self.publish(cx);
            if self.started {
                self.arm(cx);
            }
        }
    }

    pub(super) fn publish(&mut self, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let (network, devices) = rail_groups_ready(
            !self.show_network
                || (self.network.answered && self.network_discovery != NetworkDiscovery::Pending),
            !self.show_devices || (self.devices.first_answered && self.hostname_ready),
            now,
            SETTLE_MS,
        );
        // A first phone answer adds rows beneath the drives and above the plugins. Once shown they stay, also when Devices is switched on early.
        let plugins_ready = self.plugins_ready
            || devices
                && (now >= SETTLE_MS
                    || ((!self.show_devices || self.listing.answered)
                        && (!self.show_network
                            || self.network_discovery == NetworkDiscovery::Listed)));
        let mut sections = Vec::new();
        if network && self.show_network && !self.network.rows.is_empty() {
            sections.push(RailSection {
                heading: Heading::Key("settings.places.network"),
                rows: self.network.rows.clone(),
            });
        }
        if devices && self.show_devices {
            let rows = self
                .drawn()
                .map(|entry| usage::rail_row(entry, self.usage.for_entry(entry)))
                .collect::<Vec<_>>();
            if !rows.is_empty() {
                sections.push(RailSection {
                    heading: Heading::Key("settings.places.devices"),
                    rows,
                });
            }
        }
        if sections != self.sections || plugins_ready != self.plugins_ready {
            self.sections = sections;
            self.plugins_ready = plugins_ready;
            cx.notify();
        }
    }
}
