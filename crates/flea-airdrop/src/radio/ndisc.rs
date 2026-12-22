//! Neighbour discovery's own ways to change a neighbour entry, for an
//! interface others put neighbours on too. rtnetlink's is an administrator's:
//! on an entry that is there it always sets the flags, and the state where the
//! MAC is the same, whoever made it since it was looked at. What discovery
//! hears never touches a permanent or `NUD_NOARP` entry, nor the kernel's
//! `NTF_EXT_LEARNED` and `NTF_MANAGED` on any.
//!
//! An advertisement does say whether its sender is a router, and the kernel
//! takes that for any other entry with the same MAC. A solicitation doesn't, but
//! it puts its MAC over another one, makes entries, and has the kernel answer on
//! the air. So a [`Listener`] hears whose flag an advertisement took, and gives
//! it back.

use std::io;
use std::net::{Ipv6Addr, SocketAddrV6, UdpSocket};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockRef, Socket, Type};

use crate::radio::netlink::{self, attr, u32_at};
use crate::radio::rtnl::{is_router, leads_to, resolved, NDA_DST, NDMSG, RTM_NEWNEIGH};
use crate::radio::types::MacAddr;

/// Every node on the interface itself. Nothing sent here leaves the computer,
/// but the kernel takes it in as if it had come over the interface.
const THIS_NODE: Ipv6Addr = Ipv6Addr::new(0xff01, 0, 0, 0, 0, 0, 0, 1);
const NEIGHBOUR_ADVERTISEMENT: u8 = 136;
/// The advertisement's first flag: the sender is a router.
const ROUTER: u8 = 0x80;
const TARGET_LINK_ADDRESS: u8 = 2;
/// The only hop limit discovery listens to.
const HOPS: u32 = 255;
/// The discard service.
const DISCARD: u16 = 9;
/// With `MSG_CONFIRM` and nothing to send: confirm the neighbour only.
const MSG_PROBE: i32 = 0x10;
/// `RTMGRP_NEIGH`: every neighbour entry that changes.
const NEIGHBOURS: u32 = 0x4;
/// Where an `ndmsg` holds the interface's index.
const NDM_IFINDEX: usize = 4;
/// How long to wait to hear what an answer did. It's usually there at once,
/// and never comes where the answer changed nothing.
const HEARD: Duration = Duration::from_millis(100);

/// Hears of what becomes of one neighbour entry, from when it's opened.
pub(super) struct Listener {
    pub(super) index: u32,
    pub(super) addr: Ipv6Addr,
    socket: netlink::Socket,
}

impl Listener {
    pub(super) fn open(index: u32, addr: Ipv6Addr) -> io::Result<Listener> {
        let socket = netlink::Socket::listening(libc::NETLINK_ROUTE, NEIGHBOURS)?;
        Ok(Listener {
            index,
            addr,
            socket,
        })
    }

    /// Answers what the kernel is asking: the address is at `mac`, which is a
    /// router's as far as the entry says. Somebody may have put an entry of
    /// theirs in by now, and one for the same MAC then gets its flag back.
    ///
    /// The kernel tells of a change a moment after it made it, and says what
    /// is there by then. An answer that lands in just that moment looks like
    /// one that took nothing, and nothing the kernel offers can tell.
    pub(super) fn answer(&mut self, mac: MacAddr, router: bool) -> io::Result<()> {
        advertise(self.index, self.addr, mac, router)?;
        let deadline = Instant::now() + HEARD;
        let mut role = Role::new(router);
        while let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            for event in self.socket.hear(wait)? {
                if event.ty != RTM_NEWNEIGH || !self.about(&event.payload) {
                    continue;
                }
                match role.heard(event.port == 0, &event.payload, mac) {
                    Heard::Theirs => {}
                    Heard::Taken => return advertise(self.index, self.addr, mac, !router),
                    Heard::Answered => return Ok(()),
                }
            }
        }
        Ok(())
    }

    fn about(&self, ndmsg: &[u8]) -> bool {
        ndmsg.len() >= NDMSG
            && u32_at(ndmsg, NDM_IFINDEX) == self.index
            && attr(&ndmsg[NDMSG..], NDA_DST) == Some(&self.addr.octets())
    }
}

/// Whose router flag an answer met, told from the changes in their order.
struct Role {
    answered: bool,
    /// The entry had the other one before the answer, and led to this MAC or
    /// nowhere.
    other: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    /// Not what the answer did.
    Theirs,
    /// The answer replaced the flag.
    Taken,
    /// The answer is in, and took nothing.
    Answered,
}

impl Role {
    fn new(answered: bool) -> Role {
        Role {
            answered,
            other: false,
        }
    }

    fn heard(&mut self, kernel: bool, ndmsg: &[u8], mac: MacAddr) -> Heard {
        let other = is_router(ndmsg) != self.answered;
        let ours = leads_to(ndmsg, mac);
        let resolved = resolved(ndmsg);
        // An answer leaves the entry at this MAC, with the flag it had. The
        // kernel tells of its checks too, which leave the flag alone.
        if !kernel || other || !ours || !resolved {
            // One that failed keeps its flag, but the kernel names no MAC.
            self.other = other && (ours || !resolved);
            Heard::Theirs
        } else if self.other {
            Heard::Taken
        } else {
            Heard::Answered
        }
    }
}

/// Tells the kernel that `addr` is at `mac`, and whether that's a router.
/// Datagrams that wait for that go out. An entry the kernel isn't asking about
/// stays as it is, but for the router flag of one for the same MAC, and for one
/// it learned another MAC for by itself, which it checks again.
fn advertise(index: u32, addr: Ipv6Addr, mac: MacAddr, router: bool) -> io::Result<()> {
    let socket = Socket::new(Domain::IPV6, Type::RAW, Some(Protocol::ICMPV6))?;
    socket.set_multicast_hops_v6(HOPS)?;
    // No other flags: unsolicited, and not to override another address. The
    // kernel fills in the checksum.
    let flags = if router { ROUTER } else { 0 };
    let mut message = vec![NEIGHBOUR_ADVERTISEMENT, 0, 0, 0, flags, 0, 0, 0];
    message.extend_from_slice(&addr.octets());
    message.extend_from_slice(&[TARGET_LINK_ADDRESS, 1]);
    message.extend_from_slice(&mac.0);
    let to = SocketAddrV6::new(THIS_NODE, 0, 0, index);
    socket.send_to(&message, &to.into()).map(drop)
}

/// Has the kernel ask for `addr` again after it gave up, which takes something
/// to send there: an empty datagram.
pub(super) fn ask(index: u32, addr: Ipv6Addr) -> io::Result<()> {
    let to = SocketAddrV6::new(addr, DISCARD, 0, index);
    socket()?.send_to(&[], to).map(drop)
}

/// Tells the kernel that `addr` was heard from, so it needn't be probed for.
/// Sends nothing.
pub(super) fn confirm(index: u32, addr: Ipv6Addr) -> io::Result<()> {
    let to = SocketAddrV6::new(addr, DISCARD, 0, index);
    let flags = libc::MSG_CONFIRM | MSG_PROBE;
    let socket = socket()?;
    SockRef::from(&socket)
        .send_to_with_flags(&[], &to.into(), flags)
        .map(drop)
}

fn socket() -> io::Result<UdpSocket> {
    UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))
}

#[cfg(test)]
#[path = "ndisc_tests.rs"]
mod tests;
