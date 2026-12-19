//! Each mode's setup, up to starting AWDL: blocking steps on [`Ops`], each
//! recorded in the journal before it's made. A setup that fails undoes
//! itself from the journal.

use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::awdl::{Channel, Presence, RadioConstraints};

use crate::radio::types::{Announce, Error, MacAddr};

use super::{Settings, AP, GO, IBSS, MONITOR};
use crate::radio::journal::{Journal, Step};
use crate::radio::nl80211::{IfType, Kind};
use crate::radio::probe::{self, social_channel, Station};
use crate::radio::quirks::Mode;
use crate::radio::rundir::Process;
use crate::radio::sys::Ops;

/// How long the active monitor has to take a channel while it's busy.
const BUSY_WAIT: Duration = Duration::from_millis(500);

/// What a setup leaves for AWDL.
pub(crate) struct Prepared {
    pub mode: Mode,
    /// What to start owly-awdl with.
    pub awdl: crate::awdl::Config,
    pub announce: Announce,
    /// The hidden AP's hostapd, when the mode runs one.
    pub hostapd: Option<Child>,
    /// The ad-hoc cell, its frequency and how often to rejoin it, when the
    /// driver's `ibss_rejoin_secs` asks for that.
    pub rejoin: Option<(String, u32, Duration)>,
    /// The station a concurrent session runs beside.
    pub beside: Option<Beside>,
}

/// The connected station a concurrent session runs beside, and its AP's
/// frequency: the session ends if it leaves it.
pub(crate) struct Beside {
    pub station: String,
    pub freq: u32,
}

/// Sets the radio up in the station's mode. Undoes what it did if a step
/// fails.
pub(crate) fn prepare(
    ops: &dyn Ops,
    settings: &Settings,
    journal: &mut Journal,
) -> Result<Prepared, Error> {
    let station = probe::find_station(ops, settings).map_err(|m| Error::no_radio(m.say))?;
    if station.blocked {
        return Err(Error::not_now(probe::turned_off()));
    }
    let mut s = Setup {
        ops,
        settings,
        journal,
        station,
    };
    let result = match s.station.quirk.mode {
        Mode::Shared => s.shared(),
        Mode::Exclusive | Mode::ActiveMonitor => s.exclusive(),
        Mode::Concurrent => s.concurrent(),
    };
    result.inspect_err(|_| {
        if let Err(stuck) = s.journal.undo(ops) {
            tracing::error!("{stuck}");
        }
    })
}

struct Setup<'a> {
    ops: &'a dyn Ops,
    settings: &'a Settings,
    journal: &'a mut Journal,
    station: Station,
}

impl Setup<'_> {
    fn record(&mut self, step: Step) -> Result<(), Error> {
        self.journal.record(step).map_err(|e| {
            Error::no_radio(format!(
                "Can't record the radio's changes in {}: {e}",
                self.settings.run_dir.path().display()
            ))
        })
    }

    fn station_mac(&self) -> Result<MacAddr, Error> {
        self.ops
            .mac(&self.station.name)
            .ok_or_else(|| Error::no_radio(format!("{} has no MAC address.", self.station.name)))
    }

    /// AWDL on `radio`, on the station's MAC (AWDL-2), named after the
    /// host, with Block Ack, rate and A-MSDUs as radio.toml and the
    /// driver's quirks say. Unicast goes without ACKs on a fixed radio, as
    /// legacy sent it (patch `owl-05`), unless the driver's
    /// `tx_noack` says otherwise.
    fn finish(
        &self,
        mode: Mode,
        radio: RadioConstraints,
        addr: MacAddr,
        announce: Announce,
        hostapd: Option<Child>,
    ) -> Prepared {
        let name = self
            .ops
            .read(Path::new("/proc/sys/kernel/hostname"))
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "owly".into());
        let mut awdl = crate::awdl::Config::new(addr, &name, radio);
        // radio.toml's rate, else the driver's, which the table refused
        // at load if it didn't parse.
        let quirk_rate = self.station.quirk.tx_rate().ok().flatten();
        if let Some(rate) = self.settings.tx_rate.or(quirk_rate) {
            awdl.rate = rate;
        }
        awdl.accept_addba = self
            .settings
            .aggregation
            .unwrap_or(self.station.quirk.rx_ampdu);
        if let Some(no_ack) = self.station.quirk.tx_noack {
            awdl.transmit.no_ack = no_ack;
        }
        awdl.transmit.amsdu = self.settings.tx_amsdu;
        awdl.transmit.unicast_groups = self.station.quirk.unicast_groups;
        Prepared {
            mode,
            awdl,
            announce,
            hostapd,
            rejoin: None,
            beside: None,
        }
    }

    /// Adds the monitor interface AWDL injects through.
    fn monitor(&mut self, kind: Kind, mac: MacAddr) -> Result<(), Error> {
        let ops = self.ops;
        if ops.exists(MONITOR) {
            let _ = ops.del_iface(MONITOR);
        }
        self.record(Step::Interface {
            name: MONITOR.into(),
        })?;
        if let Err(e) = ops.add_iface(&self.station.phy, MONITOR, kind) {
            // Not there, so undoing mustn't take it for one that vanished
            // and reconnect the station.
            let _ = self.journal.discard_last();
            return Err(Error::no_radio(format!(
                "Couldn't add a monitor interface to {}: {e}",
                self.station.name
            )));
        }
        ops.set_managed(MONITOR, false);
        ops.set_mac(MONITOR, mac)
            .and_then(|()| ops.set_up(MONITOR, true))
            .map_err(|e| Error::no_radio(format!("Couldn't bring up the monitor interface: {e}")))
    }

    /// mt76's runtime power management off for the session, where the
    /// quirks ask.
    fn mt76(&mut self) -> Result<(), Error> {
        if !self.station.quirk.recovery.mt76_pm_off {
            return Ok(());
        }
        let ops = self.ops;
        let dir = ops.mt76_dir(&self.station.phy);
        let runtime_pm = ops.read(&dir.join("runtime-pm"));
        let deep_sleep = ops.read(&dir.join("deep-sleep"));
        let (Some(runtime_pm), Some(deep_sleep)) = (runtime_pm, deep_sleep) else {
            tracing::warn!("can't read mt76's power management in {}", dir.display());
            return Ok(());
        };
        self.record(Step::Mt76 {
            dir: dir.clone(),
            runtime_pm,
            deep_sleep,
        })?;
        let _ = ops.write(&dir.join("runtime-pm"), "0");
        let _ = ops.write(&dir.join("deep-sleep"), "0");
        Ok(())
    }

    /// Asks for `country`'s regulatory domain and waits for the kernel to
    /// apply it, then reads the channels it allows. A driver that manages
    /// its own (Intel's LAR) ignores the request, so it isn't made.
    fn regdom(&mut self, country: Option<String>) -> Result<(), Error> {
        let Some(country) = country else {
            return Ok(());
        };
        let ops = self.ops;
        let self_managed = self
            .station
            .wiphy
            .as_ref()
            .is_some_and(|w| w.self_managed_reg);
        let current = ops.regdom();
        if self_managed || current.as_deref() == Some(country.as_str()) {
            return Ok(());
        }
        self.record(Step::Regdom {
            alpha2: current.unwrap_or_else(|| "00".into()),
        })?;
        ops.set_regdom(&country).map_err(|e| {
            Error::no_radio(format!(
                "Couldn't set the regulatory domain to {country}: {e}"
            ))
        })?;
        let end = Instant::now() + Duration::from_secs(5);
        while ops.regdom().as_deref() != Some(country.as_str()) {
            if Instant::now() >= end {
                tracing::warn!("the kernel didn't apply regulatory domain {country} in 5 s");
                break;
            }
            ops.sleep(Duration::from_millis(100));
        }
        self.station.wiphy = ops.wiphy(&self.station.phy);
        self.station.regdom = ops.regdom();
        Ok(())
    }
}

fn no_channels() -> Error {
    Error::no_radio(
        "This Wi-Fi card may not transmit on any of AirDrop's channels (6, 44, 149) here.",
    )
}

/// A random, locally administered unicast MAC.
fn random_local_mac() -> std::io::Result<MacAddr> {
    let mut b = [0u8; 6];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut b)?;
    b[0] = (b[0] & 0xfc) | 0x02;
    Ok(MacAddr(b))
}

/// Gives the cell or hidden AP the station's MAC, the address the phone
/// sends to, so it ACKs the phone's unicast. A cell left on a MAC of its
/// own still lets the monitor hear everything, only unACKed, so a driver
/// that refuses gets a warning rather than no radio, as in legacy.
fn cell_mac(ops: &dyn Ops, iface: &str, mac: MacAddr) {
    if let Err(e) = ops.set_mac(iface, mac) {
        tracing::warn!(
            "couldn't give {iface} the station's MAC {mac}, so it won't ACK the phone: {e}"
        );
    }
}

/// A hidden, WPA2-protected AP with a random name and passphrase, so
/// nothing ever joins it: it's there for its MAC to ACK the phone.
fn write_hostapd_conf(path: &Path, channel: u8) -> std::io::Result<()> {
    use std::io::Write;
    let mut random = [0u8; 20];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut random)?;
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let conf = format!(
        "interface={AP}\ndriver=nl80211\nssid=owly-{}\nignore_broadcast_ssid=1\nhw_mode={}\nchannel={channel}\nieee80211n=1\nbeacon_int=1000\nwpa=2\nwpa_key_mgmt=WPA-PSK\nrsn_pairwise=CCMP\nwpa_passphrase={}\n",
        hex(&random[..4]),
        if channel == 6 { "g" } else { "a" },
        hex(&random[4..]),
    );
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(conf.as_bytes())
}

/// hostapd in the foreground, in a process group of its own, logging to
/// `log`.
fn spawn_hostapd(binary: &Path, conf: &Path, log: &Path) -> std::io::Result<Child> {
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?;
    Command::new(binary)
        .arg(conf)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .process_group(0)
        .spawn()
}

mod cells;
mod modes;
