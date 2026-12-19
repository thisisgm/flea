//! 802.11 framing: the MAC header, AWDL action frames (AWDL-3), data frames
//! and A-MSDUs (AWDL-13, AWDL-14), and Block Ack session setup (AWDL-15).
//!
//! Frames here start at the 802.11 MAC header and carry no FCS: the radio
//! adds it, and the host strips it (and any radiotap or similar header)
//! from what it receives.

use std::vec::Vec;

use crate::awdl::rate::TxRate;
use crate::awdl::wire::{Bytes, Put};
use crate::awdl::{Error, MacAddr, BSSID, OUI};

/// A frame for the radio to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// From the 802.11 MAC header on, without FCS.
    pub bytes: Vec<u8>,
    /// Its receiver: a peer, or broadcast.
    pub to: MacAddr,
    pub rate: TxRate,
    /// Sent once, with no wait for an ACK and no retries.
    pub no_ack: bool,
}

impl Frame {
    /// A management action frame (a PSF, MIF or Block Ack answer), rather
    /// than data.
    pub fn is_action(&self) -> bool {
        self.bytes.len() >= 2
            && u16::from_le_bytes([self.bytes[0], self.bytes[1]]) & fc::TYPE_SUBTYPE == fc::ACTION
    }
}

/// Frame control values, type and subtype.
pub mod fc {
    pub const ACTION: u16 = 0x00d0;
    pub const DATA: u16 = 0x0008;
    pub const QOS_DATA: u16 = 0x0088;
    pub const TYPE_SUBTYPE: u16 = 0x00fc;
    pub const TYPE: u16 = 0x000c;
    pub const TYPE_MANAGEMENT: u16 = 0x0000;
    pub const TYPE_DATA: u16 = 0x0008;
    pub const TO_DS: u16 = 0x0100;
    pub const FROM_DS: u16 = 0x0200;
    pub const MORE_FRAGMENTS: u16 = 0x0400;
    pub const RETRY: u16 = 0x0800;
    pub const PROTECTED: u16 = 0x4000;
}

/// The 802.11 MAC header's length, without QoS control.
pub const HEADER_LEN: usize = 24;
/// The AWDL action header's length (AWDL-3).
pub const ACTION_HEADER_LEN: usize = 16;
/// LLC/SNAP and the AWDL data header (AWDL-13).
pub const DATA_HEADER_LEN: usize = 16;
/// AWDL-14: the most A-MSDU subframes unpacked from one frame, as legacy
/// patch `owl-08` bounded them.
pub const MAX_AMSDU_SUBFRAMES: usize = 16;

/// The vendor-specific action category (AWDL-3).
const CATEGORY_VENDOR: u8 = 127;
/// AWDL's type within Apple's OUI.
const AWDL_TYPE: u8 = 8;
/// AWDL 1.0, major in the high nibble: what the action header carries.
const AWDL_VERSION_COMPAT: u8 = 0x10;
/// The Block Ack action category, and its ADDBA request and response.
const CATEGORY_BLOCK_ACK: u8 = 3;
const ADDBA_REQUEST: u8 = 0;
const ADDBA_RESPONSE: u8 = 1;

/// The SNAP header AWDL data frames carry (AWDL-13).
const LLC_SNAP: [u8; 8] = [0xaa, 0xaa, 0x03, OUI[0], OUI[1], OUI[2], 0x08, 0x00];
const DATA_HEAD: u16 = 0x0403;
const ETHERTYPE_IPV6: u16 = 0x86dd;

/// Action frame subtypes (AWDL-3).
pub mod subtype {
    /// Periodic Synchronization Frame.
    pub const PSF: u8 = 0;
    /// Master Indication Frame.
    pub const MIF: u8 = 3;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub fc: u16,
    /// Address 1: the receiver.
    pub dst: MacAddr,
    /// Address 2: the transmitter.
    pub src: MacAddr,
    pub bssid: MacAddr,
    /// The 12-bit sequence number.
    pub seq: u16,
}

/// What a received frame is, as far as AWDL cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Received<'a> {
    /// An AWDL PSF or MIF.
    Action {
        header: Header,
        subtype: u8,
        /// The sender's clock when it sent the frame, and when it meant to.
        phy_tx: u32,
        target_tx: u32,
        tlvs: &'a [u8],
    },
    /// A request for a Block Ack session (AWDL-15).
    AddBaRequest {
        header: Header,
        token: u8,
        params: u16,
        timeout: u16,
    },
    /// An AWDL data frame: one MSDU, or an A-MSDU.
    Data {
        header: Header,
        amsdu: bool,
        body: &'a [u8],
    },
    /// Anything else on the air.
    Other,
}

/// A frame's three-address MAC header, if it has one.
pub fn parse_header(bytes: &[u8]) -> Option<Header> {
    let b = Bytes(bytes);
    Some(Header {
        fc: b.le16(0).ok()?,
        dst: b.mac(4).ok()?,
        src: b.mac(10).ok()?,
        bssid: b.mac(16).ok()?,
        seq: b.le16(22).ok()? >> 4,
    })
}

/// Reads a frame's MAC header and classifies it.
pub fn parse(bytes: &[u8]) -> Result<Received<'_>, Error> {
    let b = Bytes(bytes);
    // Control frames (ACK, RTS, CTS, Block Ack) and extension frames have
    // no three-address header, and a monitor hears plenty of them: they're
    // not AWDL, not malformed.
    let t = b.le16(0)? & fc::TYPE;
    if t != fc::TYPE_MANAGEMENT && t != fc::TYPE_DATA {
        return Ok(Received::Other);
    }
    let header = parse_header(bytes).ok_or(Error::Truncated)?;
    let fc = header.fc;
    let frag = b.le16(22)? & 0xf;
    if fc & (fc::PROTECTED | fc::MORE_FRAGMENTS) != 0 || frag != 0 {
        return Ok(Received::Other);
    }
    let body = b.rest(HEADER_LEN)?;
    match fc & fc::TYPE_SUBTYPE {
        fc::ACTION => action(header, body),
        t @ (fc::DATA | fc::QOS_DATA) => {
            // AWDL-1: AWDL data is between peers on AWDL's BSSID, neither
            // to nor from a distribution system.
            if fc & (fc::TO_DS | fc::FROM_DS) != 0 || header.bssid != BSSID {
                return Ok(Received::Other);
            }
            if t == fc::QOS_DATA {
                let qos = Bytes(body).le16(0)?;
                Ok(Received::Data {
                    header,
                    amsdu: qos & 0x0080 != 0,
                    body: &body[2..],
                })
            } else {
                Ok(Received::Data {
                    header,
                    amsdu: false,
                    body,
                })
            }
        }
        _ => Ok(Received::Other),
    }
}

fn action(header: Header, body: &[u8]) -> Result<Received<'_>, Error> {
    let b = Bytes(body);
    if body.is_empty() {
        return Ok(Received::Other);
    }
    if b.u8(0)? == CATEGORY_BLOCK_ACK && b.u8(1)? == ADDBA_REQUEST {
        return Ok(Received::AddBaRequest {
            header,
            token: b.u8(2)?,
            params: b.le16(3)?,
            timeout: b.le16(5)?,
        });
    }
    if body.len() < ACTION_HEADER_LEN
        || body[0] != CATEGORY_VENDOR
        || body[1..4] != OUI
        || body[4] != AWDL_TYPE
        || body[5] != AWDL_VERSION_COMPAT
    {
        return Ok(Received::Other);
    }
    let subtype = body[6];
    if subtype != subtype::PSF && subtype != subtype::MIF {
        return Ok(Received::Other);
    }
    Ok(Received::Action {
        header,
        subtype,
        phy_tx: b.le32(8)?,
        target_tx: b.le32(12)?,
        tlvs: &body[ACTION_HEADER_LEN..],
    })
}

/// One packet out of a data frame, with the addresses it travels between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Msdu<'a> {
    pub dst: MacAddr,
    pub src: MacAddr,
    pub ethertype: u16,
    pub payload: &'a [u8],
}

/// The packets in a data frame's body (AWDL-13). An A-MSDU's subframes each
/// carry their own addresses; there may be at most
/// [`MAX_AMSDU_SUBFRAMES`] (AWDL-14).
pub fn msdus<'a>(header: &Header, amsdu: bool, body: &'a [u8]) -> Result<Vec<Msdu<'a>>, Error> {
    if !amsdu {
        return Ok(Vec::from([msdu(header.dst, header.src, body)?]));
    }
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        if out.len() == MAX_AMSDU_SUBFRAMES {
            return Err(Error::Malformed("too many A-MSDU subframes"));
        }
        let b = Bytes(rest);
        let dst = b.mac(0)?;
        let src = b.mac(6)?;
        let len = b.be16(12)? as usize;
        out.push(msdu(dst, src, b.slice(14, len)?)?);
        rest = &rest[14 + len..];
        if !rest.is_empty() {
            // Each subframe but the last is padded to 4 bytes.
            let pad = (4 - (14 + len) % 4) % 4;
            rest = rest.get(pad..).ok_or(Error::Truncated)?;
        }
    }
    Ok(out)
}

fn msdu(dst: MacAddr, src: MacAddr, body: &[u8]) -> Result<Msdu<'_>, Error> {
    let b = Bytes(body);
    let llc = b.slice(0, 8)?;
    // As legacy checked it: SNAP, and AWDL's protocol ID. The OUI isn't.
    if llc[..3] != LLC_SNAP[..3] || llc[6..] != LLC_SNAP[6..] {
        return Err(Error::Malformed("not AWDL's LLC/SNAP header"));
    }
    Ok(Msdu {
        dst,
        src,
        ethertype: b.be16(14)?,
        payload: b.rest(DATA_HEADER_LEN)?,
    })
}

/// Writes a MAC header on AWDL's BSSID (AWDL-1).
pub fn put_header(out: &mut Vec<u8>, fc: u16, dst: MacAddr, src: MacAddr, seq: u16) {
    out.le16(fc);
    out.le16(0); // duration
    out.mac(dst);
    out.mac(src);
    out.mac(BSSID);
    out.le16((seq & 0x0fff) << 4);
}

/// An AWDL action frame (AWDL-3): the header, stamped with `time`, the
/// sender's clock in uss, then TLVs from `tlvs`.
pub fn action_frame(
    src: MacAddr,
    seq: u16,
    subtype: u8,
    time: u32,
    tlvs: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    let mut out = Vec::with_capacity(512);
    put_header(&mut out, fc::ACTION, MacAddr::BROADCAST, src, seq);
    out.u8(CATEGORY_VENDOR);
    out.extend_from_slice(&OUI);
    out.u8(AWDL_TYPE);
    out.u8(AWDL_VERSION_COMPAT);
    out.u8(subtype);
    out.u8(0);
    out.le32(time); // PHY TX time
    out.le32(time); // target TX time
    tlvs(&mut out);
    out
}

fn put_msdu(out: &mut Vec<u8>, awdl_seq: u16, payload: &[u8]) {
    out.extend_from_slice(&LLC_SNAP);
    out.le16(DATA_HEAD);
    out.le16(awdl_seq);
    out.le16(0);
    out.be16(ETHERTYPE_IPV6);
    out.extend_from_slice(payload);
}

/// AWDL-13: a data frame carrying one IPv6 packet.
pub fn data_frame(src: MacAddr, dst: MacAddr, seq: u16, awdl_seq: u16, packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + DATA_HEADER_LEN + packet.len());
    put_header(&mut out, fc::DATA, dst, src, seq);
    put_msdu(&mut out, awdl_seq, packet);
    out
}

/// The bytes one packet adds to an A-MSDU, less the up to 3 bytes of
/// padding that may come before it.
pub fn amsdu_subframe_len(packet_len: usize) -> usize {
    14 + DATA_HEADER_LEN + packet_len
}

/// An A-MSDU of IPv6 packets to one peer, in a QoS data frame (TID 0). Its
/// subframes take consecutive AWDL sequence numbers from `awdl_seq`.
pub fn amsdu_frame(
    src: MacAddr,
    dst: MacAddr,
    seq: u16,
    awdl_seq: u16,
    packets: &[&[u8]],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(2048);
    put_header(&mut out, fc::QOS_DATA, dst, src, seq);
    out.le16(0x0080); // QoS control: A-MSDU present
    for (i, p) in packets.iter().enumerate() {
        if i > 0 {
            while !(out.len() - HEADER_LEN - 2).is_multiple_of(4) {
                out.u8(0);
            }
        }
        out.mac(dst);
        out.mac(src);
        out.be16((DATA_HEADER_LEN + p.len()) as u16);
        put_msdu(&mut out, awdl_seq.wrapping_add(i as u16), p);
    }
    out
}

/// AWDL-15: an ADDBA response accepting a request, as legacy patch
/// `owl-10` answers it: immediate Block Ack, the requested TID, no A-MSDU
/// inside A-MPDUs, a window of at most 64.
pub fn addba_response(
    src: MacAddr,
    dst: MacAddr,
    seq: u16,
    token: u8,
    requested: u16,
    timeout: u16,
) -> Vec<u8> {
    let mut window = (requested >> 6) & 0x3ff;
    if window == 0 || window > 64 {
        window = 64;
    }
    let params = (requested & 0x003c) | 0x0002 | (window << 6);
    let mut out = Vec::with_capacity(HEADER_LEN + 9);
    put_header(&mut out, fc::ACTION, dst, src, seq);
    out.u8(CATEGORY_BLOCK_ACK);
    out.u8(ADDBA_RESPONSE);
    out.u8(token);
    out.le16(0); // success
    out.le16(params);
    out.le16(timeout);
    out
}

#[cfg(test)]
mod tests;
