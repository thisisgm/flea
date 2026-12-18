use super::*;

/// An interface type, as nl80211 numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IfType {
    Adhoc,
    Station,
    Ap,
    Monitor,
    P2pGo,
    Other(u32),
}

impl IfType {
    pub fn from_nl(n: u32) -> IfType {
        match n {
            1 => IfType::Adhoc,
            2 => IfType::Station,
            3 => IfType::Ap,
            6 => IfType::Monitor,
            9 => IfType::P2pGo,
            n => IfType::Other(n),
        }
    }

    pub fn to_nl(self) -> u32 {
        match self {
            IfType::Adhoc => 1,
            IfType::Station => 2,
            IfType::Ap => 3,
            IfType::Monitor => 6,
            IfType::P2pGo => 9,
            IfType::Other(n) => n,
        }
    }

    /// As `iw` names it.
    pub fn name(self) -> String {
        match self {
            IfType::Adhoc => "IBSS".into(),
            IfType::Station => "managed".into(),
            IfType::Ap => "AP".into(),
            IfType::Monitor => "monitor".into(),
            IfType::P2pGo => "P2P-GO".into(),
            IfType::Other(n) => format!("type {n}"),
        }
    }
}

/// A channel the card has, with what the regulatory domain allows on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub freq: u32,
    pub disabled: bool,
    /// "No IR": may not start transmitting there (no beacons, no cell).
    pub no_ir: bool,
    pub radar: bool,
}

impl Channel {
    /// Whether the card may start a cell, beacon or inject there.
    pub fn may_transmit(&self) -> bool {
        !self.disabled && !self.no_ir && !self.radar
    }
}

/// One allowed mix of interfaces (`iw phy info`, "valid interface
/// combinations").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Combination {
    /// Each limit: at most `.0` interfaces of the types in `.1`.
    pub limits: Vec<(u32, Vec<IfType>)>,
    pub max: u32,
    pub channels: u32,
}

impl Combination {
    /// Whether one interface of each type fits at once, on up to
    /// `channels` channels.
    pub fn allows(&self, types: &[IfType], channels: u32) -> bool {
        if types.len() as u32 > self.max || self.channels < channels {
            return false;
        }
        let mut left: Vec<u32> = self.limits.iter().map(|l| l.0).collect();
        // Fewest choices first, so a narrow limit isn't spent on a type
        // a wider one would take.
        let mut types = types.to_vec();
        types.sort_by_key(|t| self.limits.iter().filter(|l| l.1.contains(t)).count());
        types.iter().all(|t| {
            let slot = self
                .limits
                .iter()
                .enumerate()
                .find(|(i, l)| left[*i] > 0 && l.1.contains(t));
            match slot {
                Some((i, _)) => {
                    left[i] -= 1;
                    true
                }
                None => false,
            }
        })
    }
}

/// What a wiphy can do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wiphy {
    pub index: u32,
    pub name: String,
    pub iftypes: Vec<IfType>,
    /// Types the driver doesn't count against its combinations (monitor, on
    /// mac80211 drivers).
    pub software: Vec<IfType>,
    pub combinations: Vec<Combination>,
    pub active_monitor: bool,
    /// The driver manages its own regulatory domain (Intel's LAR).
    pub self_managed_reg: bool,
    pub channels: Vec<Channel>,
}

impl Wiphy {
    pub fn supports(&self, t: IfType) -> bool {
        self.iftypes.contains(&t)
    }

    /// Whether interfaces of all these types may exist at once.
    pub fn allows(&self, types: &[IfType]) -> bool {
        self.allows_on(types, 1)
    }

    /// Whether interfaces of all these types may exist at once, each on a
    /// channel of its own where `channels` is more than one.
    pub fn allows_on(&self, types: &[IfType], channels: u32) -> bool {
        if !types.iter().all(|t| self.supports(*t)) {
            return false;
        }
        let counted: Vec<IfType> = types
            .iter()
            .copied()
            .filter(|t| !self.software.contains(t))
            .collect();
        (counted.len() <= 1 && channels <= 1)
            || self
                .combinations
                .iter()
                .any(|c| c.allows(&counted, channels))
    }

    pub fn channel(&self, freq: u32) -> Option<&Channel> {
        self.channels.iter().find(|c| c.freq == freq)
    }

    /// Merges one message of a split dump.
    pub(super) fn absorb(&mut self, msg: &[u8]) {
        for (ty, v) in attrs(msg) {
            match ty {
                ATTR_WIPHY => self.index = as_u32(v).unwrap_or(self.index),
                ATTR_WIPHY_NAME => self.name = as_str(v).unwrap_or_default(),
                ATTR_SUPPORTED_IFTYPES => self.iftypes = iftypes(v),
                ATTR_SOFTWARE_IFTYPES => self.software = iftypes(v),
                ATTR_FEATURE_FLAGS => {
                    self.active_monitor = as_u32(v).unwrap_or(0) & FEATURE_ACTIVE_MONITOR != 0;
                }
                ATTR_WIPHY_SELF_MANAGED_REG => self.self_managed_reg = true,
                ATTR_INTERFACE_COMBINATIONS => {
                    self.combinations = attrs(v).map(|(_, c)| combination(c)).collect();
                }
                ATTR_WIPHY_BANDS => {
                    for (_, band) in attrs(v) {
                        let Some(freqs) = attr(band, BAND_ATTR_FREQS) else {
                            continue;
                        };
                        for (_, f) in attrs(freqs) {
                            let Some(freq) = attr(f, FREQ_ATTR_FREQ).and_then(as_u32) else {
                                continue;
                            };
                            let c = Channel {
                                freq,
                                disabled: attr(f, FREQ_ATTR_DISABLED).is_some(),
                                no_ir: attr(f, FREQ_ATTR_NO_IR).is_some(),
                                radar: attr(f, FREQ_ATTR_RADAR).is_some(),
                            };
                            match self.channels.iter_mut().find(|x| x.freq == freq) {
                                Some(x) => *x = c,
                                None => self.channels.push(c),
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

pub(super) fn iftypes(v: &[u8]) -> Vec<IfType> {
    attrs(v).map(|(t, _)| IfType::from_nl(t.into())).collect()
}

pub(super) fn combination(v: &[u8]) -> Combination {
    let mut c = Combination::default();
    for (ty, x) in attrs(v) {
        match ty {
            COMB_LIMITS => {
                c.limits = attrs(x)
                    .map(|(_, l)| {
                        (
                            attr(l, LIMIT_MAX).and_then(as_u32).unwrap_or(0),
                            attr(l, LIMIT_TYPES).map(iftypes).unwrap_or_default(),
                        )
                    })
                    .collect();
            }
            COMB_MAXNUM => c.max = as_u32(x).unwrap_or(0),
            COMB_NUM_CHANNELS => c.channels = as_u32(x).unwrap_or(0),
            _ => {}
        }
    }
    c
}

/// A wireless interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub index: u32,
    pub name: String,
    pub iftype: IfType,
    pub wiphy: u32,
    pub mac: Option<MacAddr>,
    /// The channel it's on: an associated station's AP, a joined cell, a
    /// tuned monitor. For a multi-link station, its first link's.
    pub freq: Option<u32>,
    /// A station's network or a cell's name, once it has one.
    pub ssid: Option<Vec<u8>>,
}

impl Interface {
    pub(super) fn parse(msg: &[u8]) -> Option<Interface> {
        let freq = attr(msg, ATTR_WIPHY_FREQ).and_then(as_u32).or_else(|| {
            let links = attr(msg, ATTR_MLO_LINKS)?;
            attrs(links).find_map(|(_, l)| attr(l, ATTR_WIPHY_FREQ).and_then(as_u32))
        });
        Some(Interface {
            index: attr(msg, ATTR_IFINDEX).and_then(as_u32)?,
            name: attr(msg, ATTR_IFNAME).and_then(as_str)?,
            iftype: IfType::from_nl(attr(msg, ATTR_IFTYPE).and_then(as_u32)?),
            wiphy: attr(msg, ATTR_WIPHY).and_then(as_u32)?,
            mac: attr(msg, ATTR_MAC).and_then(|m| Some(MacAddr(m.try_into().ok()?))),
            freq,
            ssid: attr(msg, ATTR_SSID).map(<[u8]>::to_vec),
        })
    }
}

/// How a new or changed interface should run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Station,
    Adhoc,
    Ap,
    /// A monitor; an active one ACKs unicast to its own address.
    Monitor {
        active: bool,
    },
    P2pGo,
}

impl Kind {
    pub fn iftype(self) -> IfType {
        match self {
            Kind::Station => IfType::Station,
            Kind::Adhoc => IfType::Adhoc,
            Kind::Ap => IfType::Ap,
            Kind::Monitor { .. } => IfType::Monitor,
            Kind::P2pGo => IfType::P2pGo,
        }
    }

    /// The type, and a monitor's flags. Flags replace mac80211's default,
    /// control frames and other BSSs' frames passed up, so a new passive
    /// monitor gets none: with an empty set, a driver that filters by BSSID
    /// (mt76, rtw89) drops AWDL's frames, which carry AWDL's BSSID. An
    /// interface changed into a passive monitor gets the empty set, as
    /// `iw set monitor none` sends it. An active monitor asks for other
    /// BSSs' frames as well as being active: without them an mt7921e passes
    /// up a peer's action frames but drops its data frames, mDNS included.
    pub(super) fn put(self, a: &mut Attrs, new: bool) {
        a.u32(ATTR_IFTYPE, self.iftype().to_nl());
        if let Kind::Monitor { active } = self
            && (active || !new)
        {
            let mut flags = Attrs::new();
            if active {
                flags.flag(MNTR_FLAG_ACTIVE);
                flags.flag(MNTR_FLAG_OTHER_BSS);
            }
            a.nested(ATTR_MNTR_FLAGS, &flags);
        }
    }
}
