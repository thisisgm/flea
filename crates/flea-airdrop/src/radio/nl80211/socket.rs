use super::*;

/// An nl80211 connection.
pub struct Nl80211 {
    genl: Genl,
}

impl Nl80211 {
    pub fn open() -> io::Result<Nl80211> {
        Ok(Nl80211 {
            genl: Genl::open("nl80211")?,
        })
    }

    pub fn wiphy(&mut self, index: u32) -> io::Result<Wiphy> {
        let mut a = Attrs::new();
        a.u32(ATTR_WIPHY, index).flag(ATTR_SPLIT_WIPHY_DUMP);
        let msgs = self.genl.request(CMD_GET_WIPHY, NLM_F_DUMP, &a)?;
        let mut w = Wiphy::default();
        let mut found = false;
        for m in &msgs {
            if attr(m, ATTR_WIPHY).and_then(as_u32) == Some(index) {
                found = true;
                w.absorb(m);
            }
        }
        if !found {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no wiphy {index}"),
            ));
        }
        Ok(w)
    }

    pub fn interface(&mut self, ifindex: u32) -> io::Result<Interface> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex);
        let msgs = self.genl.request(CMD_GET_INTERFACE, 0, &a)?;
        msgs.iter()
            .find_map(|m| Interface::parse(m))
            .ok_or_else(|| io::Error::other(format!("no interface {ifindex}")))
    }

    /// Adds an interface on a wiphy; returns its index.
    pub fn new_interface(&mut self, wiphy: u32, name: &str, kind: Kind) -> io::Result<u32> {
        let mut a = Attrs::new();
        a.u32(ATTR_WIPHY, wiphy).str(ATTR_IFNAME, name);
        kind.put(&mut a, true);
        let msgs = self.genl.request(CMD_NEW_INTERFACE, 0, &a)?;
        msgs.iter()
            .find_map(|m| attr(m, ATTR_IFINDEX).and_then(as_u32))
            .ok_or_else(|| io::Error::other(format!("{name} was added without an index")))
    }

    pub fn del_interface(&mut self, ifindex: u32) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex);
        self.genl.request(CMD_DEL_INTERFACE, 0, &a).map(drop)
    }

    /// Changes an interface's type. The interface has to be down.
    pub fn set_kind(&mut self, ifindex: u32, kind: Kind) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex);
        kind.put(&mut a, false);
        self.genl.request(CMD_SET_INTERFACE, 0, &a).map(drop)
    }

    /// Tunes a monitor interface, 20 MHz wide (HT20).
    pub fn set_freq(&mut self, ifindex: u32, freq: u32) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex)
            .u32(ATTR_WIPHY_FREQ, freq)
            .u32(ATTR_WIPHY_CHANNEL_TYPE, CHAN_HT20);
        self.genl.request(CMD_SET_WIPHY, 0, &a).map(drop)
    }

    /// Joins (or starts) an HT20 ad-hoc cell on a fixed channel and BSSID.
    pub fn join_ibss(
        &mut self,
        ifindex: u32,
        ssid: &[u8],
        freq: u32,
        bssid: MacAddr,
        beacon_interval: u32,
    ) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex)
            .bytes(ATTR_SSID, ssid)
            .u32(ATTR_WIPHY_FREQ, freq)
            .u32(ATTR_WIPHY_CHANNEL_TYPE, CHAN_HT20)
            .flag(ATTR_FREQ_FIXED)
            .bytes(ATTR_MAC, &bssid.0)
            .u32(ATTR_BEACON_INTERVAL, beacon_interval);
        self.genl.request(CMD_JOIN_IBSS, 0, &a).map(drop)
    }

    pub fn leave_ibss(&mut self, ifindex: u32) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex);
        self.genl.request(CMD_LEAVE_IBSS, 0, &a).map(drop)
    }

    /// Starts a P2P group owner on an HT20 channel, beaconing as `mac`.
    /// It takes no clients: there's no authenticator behind it.
    pub fn start_go(&mut self, ifindex: u32, freq: u32, mac: MacAddr) -> io::Result<()> {
        let channel = if freq < 5000 {
            (freq - 2407) / 5
        } else {
            (freq - 5000) / 5
        };
        let (head, tail) = go_beacon(mac, channel as u8);
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex)
            .u32(ATTR_WIPHY_FREQ, freq)
            .u32(ATTR_CHANNEL_WIDTH, CHAN_WIDTH_20)
            .u32(ATTR_CENTER_FREQ1, freq)
            .u32(ATTR_BEACON_INTERVAL, 100)
            .u32(ATTR_DTIM_PERIOD, 2)
            .bytes(ATTR_SSID, GO_SSID)
            .u32(ATTR_HIDDEN_SSID, HIDDEN_SSID_NOT_IN_USE)
            .u32(ATTR_AUTH_TYPE, AUTHTYPE_OPEN_SYSTEM)
            .bytes(ATTR_BSS_BASIC_RATES, &GO_BASIC_RATES)
            .u8(ATTR_AP_ISOLATE, 1)
            .bytes(ATTR_BEACON_HEAD, &head)
            .bytes(ATTR_BEACON_TAIL, &tail);
        self.genl.request(CMD_START_AP, 0, &a).map(drop)
    }

    /// Drops a station's association.
    pub fn disconnect(&mut self, ifindex: u32) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(ATTR_IFINDEX, ifindex);
        self.genl.request(CMD_DISCONNECT, 0, &a).map(drop)
    }

    /// The global regulatory domain's country code (`00` for the world).
    pub fn regdom(&mut self) -> io::Result<Option<String>> {
        let msgs = self.genl.request(CMD_GET_REG, 0, &Attrs::new())?;
        Ok(msgs
            .iter()
            .find_map(|m| attr(m, ATTR_REG_ALPHA2).and_then(as_str)))
    }

    /// Asks for a regulatory domain. The kernel applies it asynchronously.
    pub fn set_regdom(&mut self, alpha2: &str) -> io::Result<()> {
        let mut a = Attrs::new();
        a.str(ATTR_REG_ALPHA2, alpha2);
        self.genl.request(CMD_REQ_SET_REG, 0, &a).map(drop)
    }
}

pub(super) const GO_SSID: &[u8] = b"DIRECT-owly";

/// 6, 12 and 24 Mbit/s, in 500 kbit/s units. A P2P group sends no CCK.
const GO_BASIC_RATES: [u8; 3] = [12, 24, 48];

/// A P2P group owner's beacon on `channel`: the part before the TIM, and
/// the part after it, as `NL80211_CMD_START_AP` takes them. OFDM rates only,
/// one-stream HT20, and a P2P IE naming `mac` as the group owner.
pub(super) fn go_beacon(mac: MacAddr, channel: u8) -> (Vec<u8>, Vec<u8>) {
    let mut head = vec![0x80, 0, 0, 0];
    head.extend([0xff; 6]);
    head.extend(mac.0);
    head.extend(mac.0);
    // Sequence control, timestamp, beacon interval (100 TU), and
    // capabilities: ESS, short preamble, short slot time.
    head.extend([0; 2 + 8]);
    head.extend([100, 0, 0x21, 0x04]);
    head.extend([0, GO_SSID.len() as u8]);
    head.extend(GO_SSID);
    // Supported rates: 6, 12 and 24 basic; 9, 18, 36, 48 and 54.
    head.extend([1, 8, 0x8c, 0x12, 0x98, 0x24, 0xb0, 0x48, 0x60, 0x6c]);
    if channel <= 14 {
        head.extend([3, 1, channel]);
    }

    let mut tail = Vec::new();
    // HT capabilities: A-MPDU parameters 0x1b, MCS 0-7.
    let mut ht_cap = [0u8; 26];
    ht_cap[2] = 0x1b;
    ht_cap[3] = 0xff;
    tail.extend([45, 26]);
    tail.extend(ht_cap);
    // HT operation: the primary channel, nothing else.
    let mut ht_op = [0u8; 22];
    ht_op[0] = channel;
    tail.extend([61, 22]);
    tail.extend(ht_op);
    // P2P IE (Wi-Fi Alliance, type 9): capability (device 0, group owner),
    // and the device ID.
    tail.extend([221, 18, 0x50, 0x6f, 0x9a, 9, 2, 2, 0, 0, 1, 3, 6, 0]);
    tail.extend(mac.0);
    (head, tail)
}
