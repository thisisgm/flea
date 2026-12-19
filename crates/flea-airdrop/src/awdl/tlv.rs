//! AWDL TLVs (docs/SPEC.md section 3.2, AWDL-4-6): splitting an action frame's body
//! into TLVs, decoding the ones a node needs, and writing its own.
//!
//! The layouts are those of docs/SPEC.md section 3.2. Offsets below are into a
//! TLV's value, after its 3-byte header.

use std::string::String;
use std::vec::Vec;

use crate::awdl::channel::{Channel, Sequence};
use crate::awdl::wire::{Bytes, Put};
use crate::awdl::{Error, MacAddr};

/// AWDL-6: TLV types.
pub mod kind {
    pub const SERVICE_RESPONSE: u8 = 2;
    pub const SYNC_PARAMS: u8 = 4;
    pub const ELECTION_PARAMS: u8 = 5;
    pub const SERVICE_PARAMS: u8 = 6;
    pub const HT_CAPABILITIES: u8 = 7;
    pub const DATA_PATH_STATE: u8 = 12;
    pub const ARPA: u8 = 16;
    pub const IEEE80211_CONTAINER: u8 = 17;
    pub const CHANNEL_SEQUENCE: u8 = 18;
    pub const SYNC_TREE: u8 = 20;
    pub const VERSION: u8 = 21;
    pub const BLOOM_FILTER: u8 = 22;
    pub const ELECTION_PARAMS_V2: u8 = 24;
}

/// Device classes in the Version TLV (AWDL-6).
pub mod devclass {
    pub const MACOS: u8 = 1;
    pub const IOS: u8 = 2;
    pub const TVOS: u8 = 8;
}

/// The AWDL version a node announces: 3.4, as legacy did.
pub const VERSION: u8 = 0x34;

/// The longest host name kept from, or written to, an ARPA TLV.
pub const NAME_MAX: usize = 64;

/// One TLV.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tlv<'a> {
    pub kind: u8,
    pub value: &'a [u8],
}

/// The TLVs in an action frame's body, in order (AWDL-4). A TLV whose
/// length runs past the end is an error, and so is a tail of fewer than 3
/// bytes unless it's all zeros: iPhones pad some MIFs that way (AWDL-5).
/// Zeros of 3 bytes or more read as empty TLVs of type 0, which is
/// deprecated and ignored, as legacy read them.
pub fn tlvs(body: &[u8]) -> Tlvs<'_> {
    Tlvs { rest: body }
}

pub struct Tlvs<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Tlvs<'a> {
    type Item = Result<Tlv<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.rest;
        if rest.len() < 3 {
            self.rest = &[];
            return if rest.iter().all(|&b| b == 0) {
                None
            } else {
                Some(Err(Error::Truncated))
            };
        }
        let len = u16::from_le_bytes([rest[1], rest[2]]) as usize;
        let Some(value) = rest.get(3..3 + len) else {
            self.rest = &[];
            return Some(Err(Error::Truncated));
        };
        self.rest = &rest[3 + len..];
        Some(Ok(Tlv {
            kind: rest[0],
            value,
        }))
    }
}

/// The Synchronization Parameters TLV (4), as far as a node reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncParams {
    /// The channel of the sender's next AW.
    pub next_aw_channel: u8,
    /// TU to the sender's next slot boundary (its TX down-counter).
    pub next_tu: u16,
    pub master_channel: u8,
    pub aw_period: u16,
    /// How often the sender sends PSFs, in TU.
    pub af_period: u16,
    pub master: MacAddr,
    pub presence_mode: u8,
    /// The sender's AW count (its next AW sequence number).
    pub aw_counter: u16,
}

impl SyncParams {
    /// Offsets 0-30, all a reader needs (section 3.2).
    pub fn parse(value: &[u8]) -> Result<SyncParams, Error> {
        let b = Bytes(value);
        Ok(SyncParams {
            next_aw_channel: b.u8(0)?,
            next_tu: b.le16(1)?,
            master_channel: b.u8(3)?,
            aw_period: b.le16(5)?,
            af_period: b.le16(7)?,
            master: b.mac(21)?,
            presence_mode: b.u8(27)?,
            aw_counter: b.le16(29)?,
        })
    }
}

/// What the Election Parameters TLVs (5 and 24) say about the sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElectionParams {
    pub master: MacAddr,
    /// Only version 2 carries it; version 1's sender syncs to itself.
    pub sync: Option<MacAddr>,
    pub height: u32,
    pub master_metric: u32,
    pub self_metric: u32,
    /// Only version 2 carries the counters.
    pub master_counter: u32,
    pub self_counter: u32,
}

impl ElectionParams {
    /// Version 1 (5): flags, ID, distance to the top master, then its
    /// address and metric and the sender's metric.
    pub fn parse_v1(value: &[u8]) -> Result<ElectionParams, Error> {
        let b = Bytes(value);
        Ok(ElectionParams {
            height: b.u8(3)? as u32,
            master: b.mac(5)?,
            master_metric: b.le32(11)?,
            self_metric: b.le32(15)?,
            sync: None,
            master_counter: 0,
            self_counter: 0,
        })
    }

    /// Version 2 (24): master and sync addresses, the master's counter,
    /// the distance, both metrics, then the sender's counter.
    pub fn parse_v2(value: &[u8]) -> Result<ElectionParams, Error> {
        let b = Bytes(value);
        Ok(ElectionParams {
            master: b.mac(0)?,
            sync: Some(b.mac(6)?),
            master_counter: b.le32(12)?,
            height: b.le32(16)?,
            master_metric: b.le32(20)?,
            self_metric: b.le32(24)?,
            self_counter: b.le32(36)?,
        })
    }
}

/// The HT Capabilities TLV (7): two reserved bytes, the HT capability
/// word, the A-MPDU parameters, the RX MCS mask, two reserved bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HtCapabilities {
    pub capabilities: u16,
    pub ampdu_params: u8,
    /// MCS 0-31, a bit each.
    pub rx_mcs: u32,
}

impl HtCapabilities {
    /// One spatial stream, all its MCS: what a node here announces.
    pub const ONE_STREAM: HtCapabilities = HtCapabilities {
        capabilities: 0x11ce,
        ampdu_params: 0x1b,
        rx_mcs: 0xff,
    };

    /// The mask may be longer than one byte; bits past MCS 31 are
    /// dropped.
    pub fn parse(value: &[u8]) -> Result<HtCapabilities, Error> {
        let b = Bytes(value);
        let end = if value.len() >= 8 {
            value.len() - 2
        } else {
            value.len()
        };
        let mask = b.slice(5, end.saturating_sub(5).max(1))?;
        let mut rx_mcs = [0u8; 4];
        for (to, from) in rx_mcs.iter_mut().zip(mask) {
            *to = *from;
        }
        Ok(HtCapabilities {
            capabilities: b.le16(2)?,
            ampdu_params: b.u8(4)?,
            rx_mcs: u32::from_le_bytes(rx_mcs),
        })
    }

    /// The largest A-MSDU the sender receives: 7935 bytes with the HT
    /// capability's max A-MSDU bit, else 3839.
    pub fn max_amsdu(&self) -> usize {
        if self.capabilities & 0x0800 != 0 {
            7935
        } else {
            3839
        }
    }

    /// Short guard interval at 20 MHz.
    pub fn sgi20(&self) -> bool {
        self.capabilities & 0x0020 != 0
    }
}

/// What a node reads from the Data Path State TLV (12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DataPathState {
    pub country: Option<[u8; 3]>,
    /// The sender's station address on its infrastructure network.
    pub infra: Option<MacAddr>,
}

mod data_path {
    pub const INFRA_INFO: u16 = 0x0001;
    pub const INFRA_ADDRESS: u16 = 0x0002;
    pub const AWDL_ADDRESS: u16 = 0x0004;
    pub const COUNTRY_CODE: u16 = 0x0100;
    pub const SOCIAL_CHANNEL_MAP: u16 = 0x0200;
}

impl DataPathState {
    /// Flags, then each optional field the flags announce, as far as legacy
    /// read them.
    pub fn parse(value: &[u8]) -> Result<DataPathState, Error> {
        use data_path::*;
        let b = Bytes(value);
        let flags = b.le16(0)?;
        let mut at = 2;
        let mut out = DataPathState::default();
        if flags & COUNTRY_CODE != 0 {
            let c = b.slice(at, 3)?;
            out.country = Some([c[0], c[1], c[2]]);
            at += 3;
        }
        if flags & SOCIAL_CHANNEL_MAP != 0 {
            b.slice(at, 2)?;
            at += 2;
        }
        if flags & INFRA_INFO != 0 {
            b.slice(at, 8)?;
            at += 8;
        }
        if flags & INFRA_ADDRESS != 0 {
            out.infra = Some(b.mac(at)?);
            at += 6;
        }
        if flags & AWDL_ADDRESS != 0 {
            b.slice(at, 6)?;
        }
        Ok(out)
    }
}

/// The host name in an ARPA TLV (16): flags, then a length-prefixed label.
/// Longer names are cut at [`NAME_MAX`] bytes.
pub fn parse_arpa(value: &[u8]) -> Result<String, Error> {
    let b = Bytes(value);
    let len = b.u8(1)? as usize;
    let name = b.slice(2, len)?;
    Ok(String::from_utf8_lossy(&name[..len.min(NAME_MAX)]).into_owned())
}

/// The Version TLV (21): version, device class.
pub fn parse_version(value: &[u8]) -> Result<(u8, u8), Error> {
    let b = Bytes(value);
    Ok((b.u8(0)?, b.u8(1)?))
}

/// What one action frame's TLVs say, decoded whole before anything acts on
/// them, so a malformed TLV late in the frame can't half-update a peer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Advert {
    pub sync: Option<SyncParams>,
    /// Version 2 when the frame has it, else version 1.
    pub election: Option<ElectionParams>,
    pub election_v2: bool,
    pub sequence: Option<Sequence>,
    pub name: Option<String>,
    /// Version, device class.
    pub version: Option<(u8, u8)>,
    pub ht: Option<HtCapabilities>,
    pub data_path: Option<DataPathState>,
}

impl Advert {
    /// Decodes an action frame's TLVs. Unknown TLVs are skipped by their
    /// length (AWDL-6), and so are those a node has no use for.
    pub fn parse(body: &[u8]) -> Result<Advert, Error> {
        let mut a = Advert::default();
        for tlv in tlvs(body) {
            let Tlv { kind, value } = tlv?;
            match kind {
                kind::SYNC_PARAMS => a.sync = Some(SyncParams::parse(value)?),
                kind::ELECTION_PARAMS => {
                    let e = ElectionParams::parse_v1(value)?;
                    if !a.election_v2 {
                        a.election = Some(e);
                    }
                }
                kind::ELECTION_PARAMS_V2 => {
                    a.election = Some(ElectionParams::parse_v2(value)?);
                    a.election_v2 = true;
                }
                kind::CHANNEL_SEQUENCE => a.sequence = Some(Sequence::parse(value)?),
                kind::ARPA => a.name = Some(parse_arpa(value)?),
                kind::VERSION => a.version = Some(parse_version(value)?),
                kind::HT_CAPABILITIES => a.ht = Some(HtCapabilities::parse(value)?),
                kind::DATA_PATH_STATE => a.data_path = Some(DataPathState::parse(value)?),
                // The sync tree's layout isn't known (docs/open-questions.md,
                // item 11) and the election doesn't need it; the rest carry
                // nothing a node acts on.
                _ => {}
            }
        }
        Ok(a)
    }
}

#[cfg(test)]
mod tests;

mod encode;
pub use encode::{
    put_all, put_arpa, put_channel_sequence, put_data_path_state, put_election_v1, put_election_v2,
    put_ht_capabilities, put_service_params, put_sync_params, put_version, Own,
};
