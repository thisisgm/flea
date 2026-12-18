use super::*;

/// What the card lacks for the mode its quirks ask for.
pub(super) fn mode_problem(station: &Station, settings: &Settings, card: &Card) -> Option<Missing> {
    match station.quirk.mode {
        Mode::Shared if !card.concurrent.monitor_beside_station => Some(missing(
            "hardware",
            "This Wi-Fi card can't run a monitor interface beside its station, which shared mode needs.",
        )),
        Mode::Exclusive if !card.ibss && !card.ap => Some(missing(
            "hardware",
            "This Wi-Fi card has neither ad-hoc mode nor an AP mode, so it can't run exclusive mode.",
        )),
        Mode::Exclusive if !card.ibss && !settings.hostapd.exists() => Some(missing(
            "backend",
            format!(
                "This Wi-Fi card has no ad-hoc mode, so exclusive mode runs a hidden AP, which needs hostapd ({}). Install hostapd.",
                settings.hostapd.display()
            ),
        )),
        Mode::Concurrent if !card.concurrent.go_beside_station => Some(missing(
            "hardware",
            "This Wi-Fi card can't run a P2P group owner on a channel of its own beside its station, which concurrent mode needs.",
        )),
        Mode::ActiveMonitor if !card.active_monitor => Some(missing(
            "hardware",
            "This Wi-Fi card's quirks ask for active-monitor mode, but the card doesn't support an active monitor.",
        )),
        _ => None,
    }
}

pub(super) fn no_channel(settings: &Settings, card: &Card) -> String {
    let mut say = "This Wi-Fi card may not transmit on any of AirDrop's channels (6, 44, 149) here"
        .to_string();
    if settings.channels.is_some() {
        say.push_str(" that /etc/flea-airdrop/radio.toml allows");
    }
    say.push('.');
    if card.regulatory.regdom.as_deref() == Some("00") && !card.regulatory.self_managed_reg {
        say.push_str(
            " The kernel's regulatory domain is the world's, which allows little; set country in /etc/flea-airdrop/radio.toml to where you are.",
        );
    }
    say
}

/// A host firewall that drops the receiver's port leaves the phone with
/// nothing to show (NET-4). ufw's settings file is readable by anyone; its
/// rules aren't, so this can only say it's on.
pub(super) fn firewall(ops: &dyn Ops) -> Option<String> {
    let conf = ops.read(Path::new("/etc/ufw/ufw.conf"))?;
    conf.lines()
        .any(|l| l.trim() == "ENABLED=yes")
        .then(|| {
            "UFW is on. Unless it allows TCP 8771 from fe80::/10 on awdl0, it blocks the AirDrop receiver and the phone never sees this computer (`omdrop firewall install` adds the rule).".to_string()
        })
}

pub fn missing(id: &'static str, say: impl Into<String>) -> Missing {
    Missing {
        id,
        say: say.into(),
    }
}

/// rfkill blocks the card.
pub fn turned_off() -> &'static str {
    "Wi-Fi is turned off on this computer. Turn it on to use AirDrop."
}

pub(super) fn world_5ghz() -> &'static str {
    "The kernel's regulatory domain is the world's, which keeps AirDrop off 5 GHz; set country in /etc/flea-airdrop/radio.toml to where you are."
}

pub fn wrong_channel(freq: u32) -> String {
    format!(
        "Your Wi-Fi network is on {freq} MHz, but AirDrop can only share channel 6, 44 or 149 with it. Moving the router to one of those makes this work."
    )
}
