use super::*;

/// What a node announces about itself, for writing its TLVs.
pub struct Own<'a> {
    pub addr: MacAddr,
    pub name: &'a str,
    pub devclass: u8,
    /// The channel the radio is on now, 0 for none.
    pub channel: u8,
    /// The channel the node calls its own: the one it serves in every slot
    /// it can.
    pub master_channel: Channel,
    pub next_tu: u16,
    pub aw_counter: u16,
    pub psf_interval_tu: u16,
    pub sequence: &'a Sequence,
    pub election: &'a crate::awdl::election::Election,
    pub ht: Option<HtCapabilities>,
}

pub(super) fn tlv(out: &mut Vec<u8>, kind: u8, value: impl FnOnce(&mut Vec<u8>)) {
    out.u8(kind);
    let len_at = out.len();
    out.le16(0);
    value(out);
    let len = (out.len() - len_at - 2) as u16;
    out[len_at..len_at + 2].copy_from_slice(&len.to_le_bytes());
}

/// The Synchronization Parameters TLV (section 3.2): the fixed fields, the AW
/// count and phase, then the channel sequence and 2 bytes of padding.
pub fn put_sync_params(out: &mut Vec<u8>, own: &Own) {
    use crate::awdl::sync::{AW_PERIOD_TU, PRESENCE_MODE};
    tlv(out, kind::SYNC_PARAMS, |v| {
        let ext = PRESENCE_MODE - 1;
        v.u8(own.channel);
        v.le16(own.next_tu);
        v.u8(own.master_channel.0);
        v.u8(0); // guard time
        v.le16(AW_PERIOD_TU);
        v.le16(own.psf_interval_tu);
        v.le16(0x1800); // flags: reserved
        v.le16(AW_PERIOD_TU); // extended AW length
        v.le16(AW_PERIOD_TU); // common AW length
        let elapsed = AW_PERIOD_TU * PRESENCE_MODE as u16 - own.next_tu.min(64);
        v.le16(AW_PERIOD_TU.saturating_sub(elapsed)); // remaining AW length
        v.extend_from_slice(&[ext, ext, ext, ext]); // min ext, max ext multicast, unicast, AF
        v.mac(own.election.master);
        v.u8(PRESENCE_MODE);
        v.u8(0);
        v.le16(own.aw_counter); // next AW sequence number
        v.le16(own.aw_counter); // AP alignment
        own.sequence.put(v);
        v.extend_from_slice(&[0, 0]);
    });
}

/// Election Parameters, version 1.
pub fn put_election_v1(out: &mut Vec<u8>, own: &Own) {
    let e = own.election;
    tlv(out, kind::ELECTION_PARAMS, |v| {
        v.u8(0); // flags
        v.le16(0); // ID
        v.u8(e.height.min(255) as u8);
        v.u8(0);
        v.mac(e.master);
        v.le32(e.master_metric);
        v.le32(e.self_metric);
        v.extend_from_slice(&[0, 0]);
    });
}

/// The Channel Sequence TLV, with its 3 bytes of padding (section 3.2).
pub fn put_channel_sequence(out: &mut Vec<u8>, own: &Own) {
    tlv(out, kind::CHANNEL_SEQUENCE, |v| {
        own.sequence.put(v);
        v.extend_from_slice(&[0, 0, 0]);
    });
}

/// Election Parameters, version 2.
pub fn put_election_v2(out: &mut Vec<u8>, own: &Own) {
    let e = own.election;
    tlv(out, kind::ELECTION_PARAMS_V2, |v| {
        v.mac(e.master);
        v.mac(e.sync);
        v.le32(e.master_counter);
        v.le32(e.height);
        v.le32(e.master_metric);
        v.le32(e.self_metric);
        v.le32(0);
        v.le32(0);
        v.le32(e.self_counter);
    });
}

/// Service Parameters, all zero: a changed SUI makes peers flush their
/// mDNS caches, and the TLV seems otherwise unused since AWDL 2.
pub fn put_service_params(out: &mut Vec<u8>) {
    tlv(out, kind::SERVICE_PARAMS, |v| {
        v.extend_from_slice(&[0; 3]);
        v.le16(0);
        v.le32(0);
    });
}

pub fn put_ht_capabilities(out: &mut Vec<u8>, ht: &HtCapabilities) {
    tlv(out, kind::HT_CAPABILITIES, |v| {
        v.le16(0);
        v.le16(ht.capabilities);
        v.u8(ht.ampdu_params);
        v.u8(ht.rx_mcs as u8);
        v.le16(0);
    });
}

/// Data Path State with legacy's flags (`0x8f24`), country `X0`, the master
/// channel in the social channel map, and our AWDL address.
pub fn put_data_path_state(out: &mut Vec<u8>, own: &Own) {
    tlv(out, kind::DATA_PATH_STATE, |v| {
        v.le16(0x8f24);
        v.extend_from_slice(b"X0\0");
        v.le16(match own.master_channel.0 {
            6 => 0x0001,
            44 => 0x0002,
            _ => 0x0004,
        });
        v.mac(own.addr);
        v.le16(0);
    });
}

/// The ARPA TLV: our host name, then `.local` as a DNS pointer.
pub fn put_arpa(out: &mut Vec<u8>, name: &str) {
    let mut end = name.len().min(NAME_MAX);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let name = &name.as_bytes()[..end];
    tlv(out, kind::ARPA, |v| {
        v.u8(3); // the one flag value IO80211Family accepts
        v.u8(name.len() as u8);
        v.extend_from_slice(name);
        v.be16(0xc00c);
    });
}

pub fn put_version(out: &mut Vec<u8>, devclass: u8) {
    tlv(out, kind::VERSION, |v| {
        v.u8(VERSION);
        v.u8(devclass);
    });
}

/// A PSF's or MIF's TLVs, in legacy's order. Both carry the HT
/// capabilities, as an iPhone's do; only MIFs carry the host name.
pub fn put_all(out: &mut Vec<u8>, own: &Own, mif: bool) {
    put_sync_params(out, own);
    put_election_v1(out, own);
    put_channel_sequence(out, own);
    put_election_v2(out, own);
    put_service_params(out);
    if let Some(ht) = &own.ht {
        put_ht_capabilities(out, ht);
    }
    if mif {
        put_arpa(out, own.name);
    }
    put_data_path_state(out, own);
    put_version(out, own.devclass);
}
