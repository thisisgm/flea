//! The brcmfmac firmware's AWDL layouts: the vendor command that carries an
//! iovar, the peer tables, a peer operation and the service payload. Pure
//! encoding and decoding. The structures are Broadcom's `wlioctl.h` ones, in
//! the firmware's little endian; the command header is the kernel's own.

use crate::awdl::tlv::kind;
use crate::proto::mdns::{Name, RData, Record};
use crate::radio::types::{MacAddr, PeerInfo};

/// Peers the firmware keeps registered at once.
pub const MAX_PEERS: usize = 8;

pub const AWDL: &str = "awdl";
pub const AWDL_CONFIG: &str = "awdl_config";
pub const ADVERTISERS: &str = "awdl_advertisers";
pub const PEER_OP: &str = "awdl_peer_op";
pub const SERVICE_PAYLOAD: &str = "awdl_afs_pload";

/// The `awdl_config` a started interface settles on.
pub const CONFIG_SETTLED: u32 = 0x73;

/// The command header: command, length, offset, set and magic, a u32 each.
const HEADER: usize = 20;
const GET_VAR: u32 = 262;
const SET_VAR: u32 = 263;

/// `awdl_peer_table`: a version and a length, a u16 each, before the nodes.
const TABLE_HEADER: usize = 4;
/// `awdl_peer_node_t`, and where its RSSI and address are.
const NODE: usize = 60;
const NODE_RSSI: usize = 6;
const NODE_ADDR: usize = 28;

/// `awdl_peer_op_node_t` before its channel sequence.
const OP_NODE: usize = 12;

pub const PEER_ADD_LEN: usize = 37;
pub const PEER_DEL_LEN: usize = 9;

/// The vendor command reading `name`, with room for `reply` bytes. The
/// driver hands the firmware as many bytes as it wants back, so the length
/// always covers the name.
pub fn get(name: &str, reply: usize) -> Vec<u8> {
    let buffer = variable(name, &[]);
    command(GET_VAR, reply.max(buffer.len()), false, &buffer)
}

/// The vendor command writing `data` to `name`.
pub fn set(name: &str, data: &[u8]) -> Vec<u8> {
    let buffer = variable(name, data);
    command(SET_VAR, buffer.len(), true, &buffer)
}

fn variable(name: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 1 + data.len());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(data);
    out
}

fn command(command: u32, len: usize, set: bool, buffer: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + buffer.len());
    for word in [command, len as u32, HEADER as u32, u32::from(set), 0] {
        out.extend_from_slice(&word.to_ne_bytes());
    }
    out.extend_from_slice(buffer);
    out
}

/// The peers in an `awdl_advertisers` reply, each once. Firmware revisions
/// may count the table's length in nodes, in bytes or in bytes with the
/// header, so all three read; nothing past the reply does, nor a partial
/// node. An empty slot, a group address and `own` are no peers.
pub fn advertisers(table: &[u8], own: MacAddr) -> Vec<PeerInfo> {
    let Some((header, nodes)) = table.split_at_checked(TABLE_HEADER) else {
        return Vec::new();
    };
    let bytes = match usize::from(u16::from_le_bytes([header[2], header[3]])) {
        count if count < NODE => count * NODE,
        len if len.is_multiple_of(NODE) => len,
        len => len - TABLE_HEADER,
    };
    let mut peers: Vec<PeerInfo> = Vec::new();
    for node in nodes[..bytes.min(nodes.len())].as_chunks::<NODE>().0 {
        let Some(mac) = station(&node[NODE_ADDR..]).filter(|mac| *mac != own) else {
            continue;
        };
        if peers.iter().any(|peer| peer.mac == mac) {
            continue;
        }
        let rssi = node[NODE_RSSI] as i8;
        peers.push(PeerInfo {
            mac,
            name: String::new(),
            devclass: 0,
            // A signal is below 0 dBm; the firmware leaves 0 for unmeasured.
            rssi: (rssi < 0).then_some(rssi),
        });
    }
    peers
}

/// The peers registered with the firmware, from an `awdl_peer_op` reply, and
/// whether they are all of them. The nodes vary in length; the first one that
/// runs past the table ends it, and there may then be more.
pub fn registered(table: &[u8]) -> (Vec<MacAddr>, bool) {
    let Some((len, nodes)) = table.split_at_checked(2) else {
        return (Vec::new(), false);
    };
    let len = usize::from(u16::from_le_bytes([len[0], len[1]]));
    let mut rest = &nodes[..len.min(nodes.len())];
    let mut macs = Vec::new();
    while let Some((node, after)) = rest.split_at_checked(OP_NODE) {
        let sequence = usize::from(u16::from_le_bytes([node[10], node[11]]));
        let Some((_, next)) = after.split_at_checked(sequence) else {
            break;
        };
        rest = next;
        if let Some(mac) = station(node).filter(|mac| !macs.contains(mac)) {
            macs.push(mac);
        }
    }
    (macs, rest.is_empty() && len <= nodes.len())
}

/// The unicast address `bytes` starts with, if it's one.
fn station(bytes: &[u8]) -> Option<MacAddr> {
    let mac = MacAddr(bytes.get(..6)?.try_into().ok()?);
    (mac.0 != [0; 6] && !mac.is_multicast()).then_some(mac)
}

/// `awdl_peer_op` ADD: version, operation, address and mode, then an HT
/// Capabilities element, the only one an AWDL peer needs.
pub fn peer_add(mac: MacAddr) -> [u8; PEER_ADD_LEN] {
    let mut op = [0; PEER_ADD_LEN];
    op[2..8].copy_from_slice(&mac.0);
    op[8] = 1;
    op[9] = 45; // HT Capabilities
    op[10] = 26;
    // 20 MHz with a short guard interval, SM power save off.
    op[11..13].copy_from_slice(&0x002c_u16.to_le_bytes());
    op[13] = 0x17; // 64 KB A-MPDUs, 4 us apart
    op[14] = 0xff; // MCS 0-7, the stream every peer has
    op
}

/// `awdl_peer_op` DEL.
pub fn peer_del(mac: MacAddr) -> [u8; PEER_DEL_LEN] {
    let mut op = [0; PEER_DEL_LEN];
    op[1] = 1;
    op[2..8].copy_from_slice(&mac.0);
    op
}

/// Service Response TLVs for an AirDrop receiver's PTR, SRV and TXT records,
/// which peers read from its action frames.
pub fn service_tlvs(records: &[Record]) -> Vec<u8> {
    let mut out = Vec::new();
    for record in records {
        let mut data = Vec::new();
        match &record.data {
            RData::Ptr(target) => put_name(&mut data, target),
            RData::Srv {
                priority,
                weight,
                port,
                target,
            } => {
                for word in [priority, weight, port] {
                    data.extend_from_slice(&word.to_be_bytes());
                }
                put_name(&mut data, target);
            }
            RData::Txt(strings) => {
                for string in strings {
                    data.push(string.len() as u8);
                    data.extend_from_slice(string);
                }
            }
            _ => continue,
        }
        let mut name = Vec::new();
        put_name(&mut name, &record.name);
        let mut value = Vec::with_capacity(name.len() + data.len() + 7);
        // The name's length counts the record type after it.
        value.extend_from_slice(&(name.len() as u16 + 1).to_le_bytes());
        value.extend_from_slice(&name);
        value.push(record.rtype as u8);
        value.extend_from_slice(&(data.len() as u16).to_le_bytes());
        value.extend_from_slice(&[0, 0]);
        value.extend_from_slice(&data);
        out.push(kind::SERVICE_RESPONSE);
        out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        out.extend_from_slice(&value);
    }
    out
}

/// A name as AWDL writes one: its labels, then `.local` as a pointer.
fn put_name(out: &mut Vec<u8>, name: &Name) {
    let labels = match name.0.split_last() {
        Some((last, rest)) if last.eq_ignore_ascii_case("local") => rest,
        _ => &name.0[..],
    };
    for label in labels {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.extend_from_slice(&[0xc0, 0x0c]);
}

/// The service payload behind the header later firmware wants: the offset of
/// the TLVs, then the length up to their end.
pub fn with_header(tlvs: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + tlvs.len());
    out.extend_from_slice(&4_u16.to_le_bytes());
    out.extend_from_slice(&(4 + tlvs.len() as u16).to_le_bytes());
    out.extend_from_slice(tlvs);
    out
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
