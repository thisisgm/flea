use super::*;

impl Setup<'_> {
    /// An ad-hoc cell on AWDL's BSSID in the station's place. Joining that
    /// "IBSS" gives the firmware an address to ACK for and a BSSID filter
    /// that passes AWDL, and mac80211 a station entry per peer, so unicast
    /// is sent, retried and ACKed the ordinary way; a monitor alone on the
    /// AX201 never sees an ACK. The cell is HT, since an iPhone sends its
    /// unicast at HT rates, which a non-HT cell neither receives nor ACKs.
    /// Cards that refuse an ad-hoc interface beside the station, even down
    /// (some AX211s), get the station itself made the cell. Returns the
    /// frequency it started on.
    pub(super) fn ibss_cell(
        &mut self,
        mac: MacAddr,
        freqs: &[u32],
    ) -> Result<(String, u32), Error> {
        let ops = self.ops;
        let name = self.station.name.clone();
        if ops.exists(IBSS) {
            let _ = ops.del_iface(IBSS);
        }
        self.record(Step::Interface { name: IBSS.into() })?;
        let cell = match ops.add_iface(&self.station.phy, IBSS, Kind::Adhoc) {
            Ok(()) => {
                ops.set_managed(IBSS, false);
                cell_mac(ops, IBSS, mac);
                IBSS.to_string()
            }
            Err(e) => {
                tracing::info!(
                    "{} refuses an ad-hoc interface beside its station ({e}); making {name} the cell",
                    self.station.phy
                );
                let key = format!("net/ipv6/conf/{name}/disable_ipv6");
                let was = ops
                    .read(&Path::new("/proc/sys").join(&key))
                    .unwrap_or_else(|| "0".into());
                self.record(Step::Ipv6 {
                    iface: name.clone(),
                    disable_ipv6: was,
                })?;
                self.record(Step::StationType {
                    station: name.clone(),
                })?;
                ops.set_kind(&name, Kind::Adhoc).map_err(|e| {
                    Error::no_radio(format!("Couldn't make {name} an ad-hoc cell: {e}"))
                })?;
                name.clone()
            }
        };
        // IP runs on awdl0. Left alone, the kernel and avahi take the cell
        // for a network too and send plain IPv6 on AWDL's BSSID.
        let _ = ops.sysctl(&format!("net/ipv6/conf/{cell}/disable_ipv6"), "1");
        ops.set_up(&cell, true)
            .map_err(|e| Error::no_radio(format!("Couldn't bring {cell} up: {e}")))?;
        for &f in freqs {
            if let Err(e) = ops.join_ibss(&cell, f) {
                tracing::info!("no ad-hoc cell on {f} MHz: {e}");
                continue;
            }
            // mac80211 scans the channel once before it starts the cell.
            if self.wait(Duration::from_secs(10), || ops.link_freq(&cell) == Some(f)) {
                return Ok((cell, f));
            }
            tracing::info!("the ad-hoc cell on {f} MHz didn't start");
            let _ = ops.leave_ibss(&cell);
        }
        Err(Error::no_radio(
            "Couldn't start AWDL's ad-hoc cell on any of AirDrop's channels.",
        ))
    }

    /// The cell on a card without ad-hoc mode: a hidden AP on the station's
    /// MAC, run by hostapd. It beacons every 1000 TU rather than the cell's
    /// 10000: the RTL8852BU's driver holds starting and stopping an AP for
    /// its beacons, so 10 s beacons made a start take 21.6 s and a stop 15 s.
    pub(super) fn ap_cell(&mut self, mac: MacAddr, freqs: &[u32]) -> Result<(u32, Child), Error> {
        let ops = self.ops;
        let hostapd = self.settings.hostapd.clone();
        if !hostapd.exists() {
            return Err(Error::no_radio(format!(
                "This Wi-Fi card has no ad-hoc mode, and there's no hostapd ({}) to run a hidden AP instead.",
                hostapd.display()
            )));
        }
        if ops.exists(AP) {
            let _ = ops.del_iface(AP);
        }
        self.record(Step::Interface { name: AP.into() })?;
        ops.add_iface(&self.station.phy, AP, Kind::Ap)
            .map_err(|e| Error::no_radio(format!("Couldn't add the AP interface {AP}: {e}")))?;
        cell_mac(ops, AP, mac);
        let _ = ops.sysctl(&format!("net/ipv6/conf/{AP}/disable_ipv6"), "1");
        ops.set_managed(AP, false);
        let run = &self.settings.run_dir;
        let conf = run.file("hostapd.conf");
        let log = run.file("hostapd.log");
        for &f in freqs {
            let channel = social_channel(f).expect("a social channel");
            write_hostapd_conf(&conf, channel)
                .map_err(|e| Error::no_radio(format!("{}: {e}", conf.display())))?;
            let mut child = spawn_hostapd(&hostapd, &conf, &log)
                .map_err(|e| Error::no_radio(format!("Couldn't start hostapd: {e}")))?;
            let process = Process::of(child.id())
                .ok_or_else(|| Error::no_radio("hostapd exited at once."))?;
            self.record(Step::Process {
                what: "hostapd".into(),
                process,
            })?;
            let started = self.wait(Duration::from_secs(5), || {
                matches!(child.try_wait(), Ok(None)) && ops.link_freq(AP) == Some(f)
            });
            if started {
                return Ok((f, child));
            }
            tracing::info!("no hidden AP on {f} MHz");
            process.stop(Duration::from_secs(2));
            let _ = child.wait();
        }
        Err(Error::no_radio(
            "Couldn't start the hidden AP on any of AirDrop's channels.",
        ))
    }

    /// The active-monitor radio, for cards with neither ad-hoc mode nor
    /// injection while associated. The monitor is an active one, which ACKs
    /// unicast to its own address, so it carries the station's MAC and
    /// stands in for the cell. An active monitor alone accepted channel
    /// changes but stayed on its old channel (MT7612U, kernel 7.2), so the
    /// station becomes a passive monitor first, which gives mac80211 the
    /// channel context that makes them take effect; it's tuned too, since
    /// with only the active monitor set to 44 an MT7612U heard nothing.
    pub(super) fn active_monitor(&mut self, mac: MacAddr, freqs: &[u32]) -> Result<u32, Error> {
        let ops = self.ops;
        let name = self.station.name.clone();
        self.record(Step::StationType {
            station: name.clone(),
        })?;
        ops.set_kind(&name, Kind::Monitor { active: false })
            .and_then(|()| ops.set_up(&name, true))
            .map_err(|e| Error::no_radio(format!("Couldn't make {name} a monitor: {e}")))?;
        self.monitor(Kind::Monitor { active: true }, mac)?;
        for &f in freqs {
            // wpa_supplicant lets go of the station a moment after
            // NetworkManager does, and makes it a station again as it goes.
            // If that happens after the station became a monitor, cfg80211
            // won't tune the monitor (EBUSY) until the station is a monitor
            // again.
            let mut tries = 0;
            let mut tuned = Ok(());
            self.wait(BUSY_WAIT, || {
                tries += 1;
                if let Some(t) = ops.iface_type(&name).filter(|t| t != "monitor") {
                    tracing::info!("{name} is {t} again; making it a monitor");
                    let _ = ops.set_up(&name, false);
                    let _ = ops.set_kind(&name, Kind::Monitor { active: false });
                    let _ = ops.set_up(&name, true);
                }
                let _ = ops.set_freq(&name, f);
                tuned = ops.set_freq(MONITOR, f);
                !matches!(&tuned, Err(e) if e.kind() == io::ErrorKind::ResourceBusy)
            });
            match tuned {
                Ok(()) => {
                    if tries > 1 {
                        tracing::info!("the active monitor tuned to {f} MHz after {tries} tries");
                    }
                    return Ok(f);
                }
                Err(e) => tracing::info!("the active monitor can't tune to {f} MHz: {e}"),
            }
        }
        Err(Error::no_radio(
            "Couldn't tune the active monitor to any of AirDrop's channels.",
        ))
    }

    /// Polls `done` every 50 ms for up to `limit`.
    pub(super) fn wait(&self, limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let mut waited = Duration::ZERO;
        loop {
            if done() {
                return true;
            }
            if waited >= limit {
                return false;
            }
            self.ops.sleep(Duration::from_millis(50));
            waited += Duration::from_millis(50);
        }
    }
}
