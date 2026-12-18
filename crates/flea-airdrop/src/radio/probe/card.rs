use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    pub phy: String,
    /// An ad-hoc cell, for exclusive mode.
    pub ibss: bool,
    /// An AP, for exclusive mode's hidden AP on cards without ad-hoc mode.
    pub ap: bool,
    /// An active monitor, which ACKs unicast to its own address.
    pub active_monitor: bool,
    #[serde(flatten)]
    pub concurrent: Concurrent,
    #[serde(flatten)]
    pub regulatory: Regulatory,
    /// AWDL's social channels (AWDL-11), and whether the card may transmit
    /// on each. In [`capabilities`], 5 GHz is `world` where
    /// [`Station::world_only`] keeps AirDrop off it.
    pub channels: Vec<ChannelUse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Regulatory {
    pub self_managed_reg: bool,
    pub regdom: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Concurrent {
    /// A monitor interface beside the station, for shared mode. Whether
    /// the card can also inject while associated only a test shows; the
    /// quirks table records it.
    pub monitor_beside_station: bool,
    /// An ad-hoc interface beside the station; else exclusive mode makes
    /// the station itself the cell.
    pub ibss_beside_station: bool,
    /// A P2P group owner beside the station, each on a channel of its own,
    /// for concurrent mode.
    pub go_beside_station: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChannelUse {
    pub channel: u8,
    pub freq: u32,
    /// The card has it and may start transmitting there.
    pub transmit: bool,
    /// Why not, when it may not: `absent`, `disabled`, `no-ir` or `radar`
    /// from the card, or `world`: the world's regulatory domain and no
    /// country set, which keep AirDrop off 5 GHz.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
}

/// What nl80211 says the card can do.
pub fn card(ops: &dyn Ops, station: &Station) -> Option<Card> {
    let w = station.wiphy.as_ref()?;
    let channels = SOCIAL
        .iter()
        .map(|&(channel, freq)| {
            let why = match w.channel(freq) {
                None => Some("absent"),
                Some(c) if c.disabled => Some("disabled"),
                Some(c) if c.radar => Some("radar"),
                Some(c) if c.no_ir => Some("no-ir"),
                Some(_) => None,
            };
            ChannelUse {
                channel,
                freq,
                transmit: why.is_none(),
                why,
            }
        })
        .collect();
    Some(Card {
        phy: station.phy.clone(),
        ibss: w.supports(IfType::Adhoc),
        ap: w.supports(IfType::Ap),
        active_monitor: w.active_monitor,
        concurrent: Concurrent {
            monitor_beside_station: w.allows(&[IfType::Station, IfType::Monitor]),
            ibss_beside_station: w.allows(&[IfType::Station, IfType::Adhoc, IfType::Monitor]),
            go_beside_station: w.allows_on(&[IfType::Station, IfType::P2pGo, IfType::Monitor], 2),
        },
        regulatory: Regulatory {
            self_managed_reg: w.self_managed_reg,
            regdom: ops.regdom(),
        },
        channels,
    })
}
