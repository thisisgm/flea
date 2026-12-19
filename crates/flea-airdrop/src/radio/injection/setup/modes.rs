use super::*;

impl Setup<'_> {
    /// Shared mode: AWDL on the AP's channel, with the station left
    /// associated. A monitor interface carries the station's MAC, and the
    /// station ACKs the phone's unicast.
    pub(super) fn shared(&mut self) -> Result<Prepared, Error> {
        let name = self.station.name.clone();
        let freq = self.connected_freq().ok_or_else(|| {
            Error::not_now(
                "Wi-Fi isn't connected (or isn't passing traffic), and AirDrop shares its channel. Connect to Wi-Fi and try again.",
            )
        })?;
        let channel =
            social_channel(freq).ok_or_else(|| Error::not_now(probe::wrong_channel(freq)))?;
        let sta_mac = self.station_mac()?;

        if self
            .settings
            .reconnect_after
            .unwrap_or(self.station.quirk.recovery.reconnect_after_monitor)
        {
            self.record(Step::Reconnect {
                station: name.clone(),
            })?;
        }
        // Before the monitor, so teardown deletes the monitor first and
        // then gives power management back.
        self.mt76()?;
        // On the station's MAC, the address the phone sends to.
        self.monitor(Kind::Monitor { active: false }, sta_mac)?;
        tracing::info!(
            station = %name, driver = %self.station.driver, channel,
            "shared mode on {name} ({freq} MHz)"
        );
        let radio = RadioConstraints {
            channel: Channel(channel),
            presence: Presence::Share,
        };
        Ok(self.finish(Mode::Shared, radio, sta_mac, Announce::SHARED, None))
    }

    /// The frequency of the station's AP once it's associated and its
    /// gateway answers. Wi-Fi takes a few seconds after a driver reload to
    /// associate and get an address; don't judge a link that's still coming
    /// up.
    pub(super) fn connected_freq(&self) -> Option<u32> {
        let name = &self.station.name;
        for _ in 0..15 {
            if let Some(freq) = self.ops.link_freq(name)
                && self.ops.gateway_reachable(name)
            {
                return Some(freq);
            }
            self.ops.sleep(Duration::from_secs(1));
        }
        None
    }

    /// Concurrent mode: the station left associated wherever it is, and
    /// a P2P group owner on a social channel beside it, on a random local
    /// MAC that the monitor and AWDL carry too. The GO ACKs the phone's
    /// unicast. Nothing falls back to taking Wi-Fi down.
    pub(super) fn concurrent(&mut self) -> Result<Prepared, Error> {
        let ops = self.ops;
        let name = self.station.name.clone();
        let freqs = self.station.tx_channels(self.settings);
        if freqs.is_empty() {
            return Err(no_channels());
        }
        let station_freq = self.connected_freq().ok_or_else(|| {
            Error::not_now(
                "Wi-Fi isn't connected (or isn't passing traffic), and this card's AirDrop runs beside it. Connect to Wi-Fi and try again.",
            )
        })?;
        let mac = random_local_mac()
            .map_err(|e| Error::no_radio(format!("Couldn't pick a MAC address: {e}")))?;

        if ops.exists(GO) {
            let _ = ops.del_iface(GO);
        }
        self.record(Step::Interface { name: GO.into() })?;
        if let Err(e) = ops.add_iface(&self.station.phy, GO, Kind::P2pGo) {
            let _ = self.journal.discard_last();
            return Err(Error::no_radio(format!(
                "Couldn't add a P2P group owner to {}: {e}",
                self.station.phy
            )));
        }
        ops.set_managed(GO, false);
        // IP runs on awdl0, as on exclusive mode's cell.
        let _ = ops.sysctl(&format!("net/ipv6/conf/{GO}/disable_ipv6"), "1");
        ops.set_mac(GO, mac)
            .and_then(|()| ops.set_up(GO, true))
            .map_err(|e| Error::no_radio(format!("Couldn't bring up {GO}: {e}")))?;
        let freq = freqs
            .iter()
            .copied()
            .find(|&f| match ops.start_go(GO, f, mac) {
                Ok(()) => true,
                Err(e) => {
                    tracing::info!("no P2P group owner on {f} MHz: {e}");
                    false
                }
            })
            .ok_or_else(|| {
                Error::no_radio("Couldn't start the P2P group owner on any of AirDrop's channels.")
            })?;
        self.monitor(Kind::Monitor { active: false }, mac)?;
        let channel = social_channel(freq).expect("a social channel");
        tracing::info!(
            station = %name, driver = %self.station.driver, channel,
            "P2P group owner on channel {channel}, beside {name} on {station_freq} MHz"
        );
        let radio = RadioConstraints {
            channel: Channel(channel),
            presence: Presence::Fixed,
        };
        let mut prepared = self.finish(Mode::Concurrent, radio, mac, Announce::FIXED, None);
        prepared.beside = Some(Beside {
            station: name,
            freq: station_freq,
        });
        Ok(prepared)
    }

    /// Exclusive and active-monitor modes: the station off the air, and
    /// AWDL alone on one channel the card may transmit on.
    pub(super) fn exclusive(&mut self) -> Result<Prepared, Error> {
        let ops = self.ops;
        let name = self.station.name.clone();
        let mode = self.station.quirk.mode;
        let sta_mac = self.station_mac()?;
        // Without a regulatory domain to ask for, the channels the card may
        // use are known now: don't take Wi-Fi down for none.
        if self.settings.country.is_none() && self.station.tx_channels(self.settings).is_empty() {
            return Err(no_channels());
        }
        // Without one in radio.toml, the country the kernel has from the AP:
        // it forgets it once the station is down, and the world's domain
        // left in its place allows no cell on 5 GHz.
        let country = self.settings.country.clone().or_else(|| {
            ops.regdom()
                .filter(|c| c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase()))
        });

        // What to reconnect to afterwards; it has to be read while
        // connected. NetworkManager has to let go of the station, or it
        // brings it straight back.
        let connection = ops.nm_connection(&name);
        self.record(Step::Station {
            station: name.clone(),
            connection,
        })?;
        ops.set_managed(&name, false);
        ops.set_up(&name, false)
            .map_err(|e| Error::no_radio(format!("Couldn't take {name} down: {e}")))?;
        // Before the interfaces, so teardown gives power management back
        // once they're gone.
        self.mt76()?;

        self.regdom(country)?;
        let freqs = self.station.tx_channels(self.settings);
        if freqs.is_empty() {
            return Err(no_channels());
        }

        let mut hostapd = None;
        let mut rejoin = None;
        let freq = if mode == Mode::ActiveMonitor {
            self.active_monitor(sta_mac, &freqs)?
        } else {
            let freq = if self.station.has(IfType::Adhoc) {
                let (cell, freq) = self.ibss_cell(sta_mac, &freqs)?;
                rejoin = self
                    .station
                    .quirk
                    .ibss_rejoin_secs
                    .map(|s| (cell, freq, Duration::from_secs(s)));
                freq
            } else {
                let (freq, child) = self.ap_cell(sta_mac, &freqs)?;
                hostapd = Some(child);
                freq
            };
            self.monitor(Kind::Monitor { active: false }, sta_mac)?;
            freq
        };
        let channel = social_channel(freq).expect("a social channel");
        tracing::info!(
            station = %name, driver = %self.station.driver, channel,
            "{mode} mode on channel {channel}"
        );
        // Our one channel in every slot, which is where we are, rather than
        // only the slots the phone gives it, which move while the phone
        // makes room for us.
        let radio = RadioConstraints {
            channel: Channel(channel),
            presence: Presence::Fixed,
        };
        let mut prepared = self.finish(mode, radio, sta_mac, Announce::FIXED, hostapd);
        prepared.rejoin = rejoin;
        Ok(prepared)
    }
}
