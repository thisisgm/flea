//! The narrow native AWDL SNAP path for multicast mDNS: a receiver's
//! announcements, a browser's queries and the replies to other browsers'.
//! The daemon sends no frame that isn't exactly one of those.

use std::io;
use std::net::Ipv6Addr;
use std::os::fd::AsRawFd;

use super::types::{Link, MacAddr};

mod policy;
pub use policy::Content;

const MAC: [u8; 6] = [0x33, 0x33, 0, 0, 0, 0xfb];
const GROUP: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
const SNAP: [u8; 10] = [0xaa, 0xaa, 3, 0, 0x17, 0xf2, 8, 0, 3, 4];
const PORT: [u8; 2] = 5353u16.to_be_bytes();
const DNS_OFFSET: usize = 78;
pub const MAX_FRAME: usize = 1500;

pub fn build(mac: MacAddr, address: Ipv6Addr, sequence: u16, dns: &[u8]) -> io::Result<Vec<u8>> {
    if !(12..=MAX_FRAME - DNS_OFFSET).contains(&dns.len()) {
        return Err(io::Error::other("Invalid mDNS message length."));
    }
    let len = (8 + dns.len()) as u16;
    let mut frame = Vec::with_capacity(DNS_OFFSET + dns.len());
    frame.extend_from_slice(&MAC);
    frame.extend_from_slice(&mac.0);
    frame.extend_from_slice(&((DNS_OFFSET - 14 + dns.len()) as u16).to_be_bytes());
    frame.extend_from_slice(&SNAP);
    frame.extend_from_slice(&sequence.to_le_bytes());
    frame.extend_from_slice(&[0, 0, 0x86, 0xdd]);
    frame.extend_from_slice(&[0x60, 0, 0, 0]);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&[17, 255]);
    frame.extend_from_slice(&address.octets());
    frame.extend_from_slice(&GROUP.octets());
    frame.extend_from_slice(&PORT);
    frame.extend_from_slice(&PORT);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(dns);
    let checksum = match udp_checksum(&frame) {
        0 => u16::MAX,
        sum => sum,
    }
    .to_be_bytes();
    frame[76..78].copy_from_slice(&checksum);
    Ok(frame)
}

fn udp_checksum(frame: &[u8]) -> u16 {
    let udp = &frame[70..];
    let seed = udp.len() as u32 + 17;
    let mut sum = frame[38..70]
        .chunks(2)
        .chain(udp.chunks(2))
        .fold(seed, |sum, bytes| {
            sum + u32::from(u16::from_be_bytes([
                bytes[0],
                bytes.get(1).copied().unwrap_or(0),
            ]))
        });
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// What a frame says, if it's one [`build`] makes from this link's address
/// around a message AirDrop sends.
pub fn validate(frame: &[u8], mac: MacAddr, address: Ipv6Addr) -> Option<Content> {
    if !enveloped(frame, mac, address) {
        return None;
    }
    Content::read(&frame[DNS_OFFSET..], address)
}

fn enveloped(frame: &[u8], mac: MacAddr, address: Ipv6Addr) -> bool {
    (DNS_OFFSET + 12..=MAX_FRAME).contains(&frame.len())
        && frame[..6] == MAC
        && frame[6..12] == mac.0
        && frame[12..14] == ((frame.len() - 14) as u16).to_be_bytes()
        && frame[14..24] == SNAP
        && frame[26..30] == [0, 0, 0x86, 0xdd]
        && frame[30..34] == [0x60, 0, 0, 0]
        && frame[34..36] == ((frame.len() - 70) as u16).to_be_bytes()
        && frame[36..38] == [17, 255]
        && frame[38..54] == address.octets()
        && frame[54..70] == GROUP.octets()
        && frame[70..72] == PORT
        && frame[72..74] == PORT
        && frame[74..76] == frame[34..36]
        && udp_checksum(frame) == 0
}

pub(crate) fn transmit(link: &Link, frame: &[u8]) -> io::Result<Content> {
    let native = link.backend == "native"
        && super::brcm::native_index() == Some(link.index)
        && super::brcm::is_broadcom(&link.name);
    let content = native
        .then(|| validate(frame, link.mac, link.addr))
        .flatten()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid native mDNS frame."))?;
    let fd = super::native::packet_socket(link.index, false)?;
    // SAFETY: the fd is an open packet socket bound to native awdl0, and the buffer is live.
    let sent = unsafe { libc::send(fd.as_raw_fd(), frame.as_ptr().cast(), frame.len(), 0) };
    if sent < 0 {
        return Err(io::Error::last_os_error());
    }
    if sent as usize != frame.len() {
        return Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "Incomplete native mDNS frame.",
        ));
    }
    Ok(content)
}
