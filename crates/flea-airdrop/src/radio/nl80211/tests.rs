use super::*;
use crate::radio::netlink::attr;

/// Element IDs, if `ies` is a well-formed run of elements.
fn elements(ies: &[u8]) -> Option<Vec<u8>> {
    let mut ids = Vec::new();
    let mut at = 0;
    while at < ies.len() {
        let len = usize::from(*ies.get(at + 1)?);
        ies.get(at + 2..at + 2 + len)?;
        ids.push(ies[at]);
        at += 2 + len;
    }
    Some(ids)
}

#[test]
fn a_go_beacon_carries_its_address_in_well_formed_elements() {
    let mac: MacAddr = "02:25:00:aa:00:01".parse().unwrap();
    let (head, tail) = go_beacon(mac, 6);
    assert_eq!(head[0], 0x80, "a beacon");
    assert_eq!(&head[10..16], &mac.0, "source");
    assert_eq!(&head[16..22], &mac.0, "BSSID");
    assert_eq!(elements(&head[36..]).unwrap(), [0, 1, 3]);
    assert_eq!(&head[38..38 + GO_SSID.len()], GO_SSID);
    assert_eq!(head.last(), Some(&6), "DS parameter set");
    assert_eq!(elements(&tail).unwrap(), [45, 61, 221]);
    assert_eq!(&tail[tail.len() - 6..], &mac.0, "P2P device ID");

    let (head, tail) = go_beacon(mac, 44);
    assert_eq!(elements(&head[36..]).unwrap(), [0, 1], "no DS on 5 GHz");
    assert_eq!(tail[2 + 26 + 2], 44, "HT operation's primary channel");
}

fn monitor_flags(kind: Kind, new: bool) -> Option<Vec<u8>> {
    let mut a = Attrs::new();
    kind.put(&mut a, new);
    attr(&a.0, ATTR_MNTR_FLAGS).map(<[u8]>::to_vec)
}

#[test]
fn a_new_passive_monitor_keeps_mac80211s_default_flags() {
    assert_eq!(monitor_flags(Kind::Monitor { active: false }, true), None);
    // Changing a station into one: `iw set monitor none`.
    assert_eq!(
        monitor_flags(Kind::Monitor { active: false }, false),
        Some(vec![])
    );
    let mut active = Attrs::new();
    active.flag(MNTR_FLAG_ACTIVE);
    active.flag(MNTR_FLAG_OTHER_BSS);
    for new in [true, false] {
        assert_eq!(
            monitor_flags(Kind::Monitor { active: true }, new),
            Some(active.0.clone())
        );
    }
    assert_eq!(monitor_flags(Kind::Adhoc, true), None);
}

fn flags(types: &[u32]) -> Attrs {
    let mut a = Attrs::new();
    for t in types {
        a.flag(*t as u16);
    }
    a
}

fn freq(f: u32, extra: &[u16]) -> Attrs {
    let mut a = Attrs::new();
    a.u32(FREQ_ATTR_FREQ, f);
    for e in extra {
        a.flag(*e);
    }
    a
}

/// The two halves of a split dump for a card like the MT7925: station,
/// IBSS, AP and monitor, monitor counted as software, one combination
/// of a station and an AP or IBSS.
fn dump() -> Vec<Vec<u8>> {
    let mut first = Attrs::new();
    first
        .u32(ATTR_WIPHY, 0)
        .str(ATTR_WIPHY_NAME, "phy0")
        .nested(ATTR_SUPPORTED_IFTYPES, &flags(&[1, 2, 3, 6]))
        .nested(ATTR_SOFTWARE_IFTYPES, &flags(&[6]))
        .u32(ATTR_FEATURE_FLAGS, FEATURE_ACTIVE_MONITOR | 1);
    let mut freqs = Attrs::new();
    freqs
        .nested(0, &freq(2437, &[]))
        .nested(1, &freq(5220, &[FREQ_ATTR_NO_IR]))
        .nested(2, &freq(5260, &[FREQ_ATTR_RADAR]))
        .nested(3, &freq(5745, &[FREQ_ATTR_DISABLED]));
    let mut band = Attrs::new();
    band.nested(BAND_ATTR_FREQS, &freqs);
    let mut bands = Attrs::new();
    bands.nested(0, &band);
    let mut limit_sta = Attrs::new();
    limit_sta
        .u32(LIMIT_MAX, 1)
        .nested(LIMIT_TYPES, &flags(&[2]));
    let mut limit_ap = Attrs::new();
    limit_ap
        .u32(LIMIT_MAX, 1)
        .nested(LIMIT_TYPES, &flags(&[1, 3]));
    let mut limits = Attrs::new();
    limits.nested(1, &limit_sta).nested(2, &limit_ap);
    let mut comb = Attrs::new();
    comb.nested(COMB_LIMITS, &limits)
        .u32(COMB_MAXNUM, 2)
        .u32(COMB_NUM_CHANNELS, 1);
    let mut combs = Attrs::new();
    combs.nested(1, &comb);
    let mut second = Attrs::new();
    second
        .u32(ATTR_WIPHY, 0)
        .nested(ATTR_WIPHY_BANDS, &bands)
        .nested(ATTR_INTERFACE_COMBINATIONS, &combs);
    vec![first.0, second.0]
}

#[test]
fn a_split_dump_merges_into_one_wiphy() {
    let mut w = Wiphy::default();
    for m in dump() {
        w.absorb(&m);
    }
    assert_eq!(w.name, "phy0");
    assert!(w.supports(IfType::Adhoc) && w.supports(IfType::Monitor));
    assert!(w.active_monitor);
    assert!(!w.self_managed_reg);
    let allowed: Vec<_> = w
        .channels
        .iter()
        .filter(|c| c.may_transmit())
        .map(|c| c.freq)
        .collect();
    assert_eq!(allowed, [2437]);
    assert!(w.channel(5220).unwrap().no_ir);
    // A monitor beside anything; an IBSS beside the station; not two
    // stations.
    assert!(w.allows(&[IfType::Station, IfType::Monitor]));
    assert!(w.allows(&[IfType::Station, IfType::Adhoc, IfType::Monitor]));
    assert!(w.allows(&[IfType::Station, IfType::Ap]));
    assert!(!w.allows(&[IfType::Adhoc, IfType::Ap]));
    assert!(!w.allows(&[IfType::Station, IfType::Station]));
    assert!(!w.allows(&[IfType::Other(10)]));
}

#[test]
fn combinations_spend_narrow_limits_first() {
    let c = Combination {
        limits: vec![
            (1, vec![IfType::Station, IfType::Ap]),
            (1, vec![IfType::Ap]),
        ],
        max: 2,
        channels: 1,
    };
    assert!(c.allows(&[IfType::Ap, IfType::Station], 1));
    assert!(!c.allows(&[IfType::Station, IfType::Station], 1));
    assert!(!c.allows(&[IfType::Ap, IfType::Station], 2), "one channel");
}

#[test]
fn a_go_on_a_channel_of_its_own_needs_a_two_channel_combination() {
    let mut w = Wiphy {
        iftypes: vec![IfType::Station, IfType::P2pGo, IfType::Monitor],
        software: vec![IfType::Monitor],
        combinations: vec![Combination {
            limits: vec![(1, vec![IfType::Station]), (1, vec![IfType::P2pGo])],
            max: 2,
            channels: 1,
        }],
        ..Wiphy::default()
    };
    let types = [IfType::Station, IfType::P2pGo, IfType::Monitor];
    assert!(w.allows(&types));
    assert!(!w.allows_on(&types, 2));
    w.combinations[0].channels = 2;
    assert!(w.allows_on(&types, 2));
}

#[test]
fn an_interface_parses_with_its_channel() {
    let mut a = Attrs::new();
    a.u32(ATTR_IFINDEX, 2)
        .str(ATTR_IFNAME, "wlan0")
        .u32(ATTR_IFTYPE, 2)
        .u32(ATTR_WIPHY, 0)
        .bytes(ATTR_MAC, &[0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0x01])
        .bytes(ATTR_SSID, b"home");
    let i = Interface::parse(&a.0).unwrap();
    assert_eq!(i.iftype, IfType::Station);
    assert_eq!(i.mac.unwrap().to_string(), "aa:bb:cc:dd:ee:01");
    assert_eq!(i.freq, None, "not associated");

    // A multi-link station has its channels per link.
    let mut link = Attrs::new();
    link.u32(ATTR_WIPHY_FREQ, 5220);
    let mut links = Attrs::new();
    links.nested(1, &link);
    a.nested(ATTR_MLO_LINKS, &links);
    assert_eq!(Interface::parse(&a.0).unwrap().freq, Some(5220));
    a.u32(ATTR_WIPHY_FREQ, 2437);
    assert_eq!(Interface::parse(&a.0).unwrap().freq, Some(2437));
}

/// The real card, read-only, when there is one: what `iw` shows.
#[test]
fn this_computers_wifi_reads_without_root() {
    let Ok(mut nl) = Nl80211::open() else { return };
    let Ok(dir) = std::fs::read_dir("/sys/class/ieee80211") else {
        return;
    };
    for e in dir.flatten() {
        let index: u32 = std::fs::read_to_string(e.path().join("index"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let w = nl.wiphy(index).unwrap();
        assert_eq!(w.name, e.file_name().to_string_lossy());
        assert!(w.supports(IfType::Station), "{w:?}");
        assert!(!w.channels.is_empty(), "{w:?}");
    }
    assert!(nl.regdom().is_ok());
}
