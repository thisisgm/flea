//! rtnetlink, for what the radio does to links and addresses: bring an
//! interface up or down, give it the station's MAC (AWDL-2), give `awdl0`
//! its link-local address without DAD (NET-1), and give each AWDL peer a
//! neighbour entry (NET-2).

use std::io;
use std::net::Ipv6Addr;

use crate::radio::ndisc::{self, Listener};
use crate::radio::types::MacAddr;

use crate::radio::netlink::{attr, u16_at, Attrs, Socket, NLM_F_CREATE, NLM_F_EXCL, NLM_F_REPLACE};

const RTM_NEWLINK: u16 = 16;
const RTM_NEWADDR: u16 = 20;
const RTM_DELADDR: u16 = 21;
pub(super) const RTM_NEWNEIGH: u16 = 28;
const RTM_DELNEIGH: u16 = 29;
const RTM_GETNEIGH: u16 = 30;

const IFLA_ADDRESS: u16 = 1;
const IFLA_MTU: u16 = 4;
const IFF_UP: u32 = 0x1;

const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_FLAGS: u16 = 8;
const IFA_F_NODAD: u32 = 0x02;
const RT_SCOPE_LINK: u8 = 253;
pub(super) const NDA_DST: u16 = 1;
const NDA_LLADDR: u16 = 2;
const NDA_PROTOCOL: u16 = 12;
/// Who pinned a neighbour entry, which the kernel keeps with it: a number no
/// routing program in iproute2's `rt_protos` has.
const FLEA: u8 = 0xf1;
const NUD_INCOMPLETE: u16 = 0x01;
/// `NUD_REACHABLE`, `NUD_STALE`, `NUD_DELAY` and `NUD_PROBE`: the kernel has
/// an address, and checks it now and then.
const NUD_CHECKED: u16 = 0x02 | 0x04 | 0x08 | 0x10;
const NUD_FAILED: u16 = 0x20;
const NUD_NOARP: u16 = 0x40;
const NUD_PERMANENT: u16 = 0x80;
/// The kernel's own `NUD_VALID`: the entry has an address, and only then is
/// `NDA_LLADDR` told of it.
const NUD_VALID: u16 = NUD_CHECKED | NUD_NOARP | NUD_PERMANENT;
/// Where an `ndmsg` holds the entry's state.
const NDM_STATE: usize = 8;
/// Where it holds the flags, and the one that says it's a router's.
const NDM_FLAGS: usize = 10;
const NTF_ROUTER: u8 = 0x80;
/// How long an `ndmsg` is, with the attributes after it.
pub(super) const NDMSG: usize = 12;
const AF_UNSPEC: u8 = 0;
const AF_INET6: u8 = 10;

pub struct Rtnl {
    socket: Socket,
}

impl Rtnl {
    pub fn open() -> io::Result<Rtnl> {
        Ok(Rtnl {
            socket: Socket::new(libc::NETLINK_ROUTE)?,
        })
    }

    fn set_link(&mut self, index: u32, flags: u32, change: u32, a: &Attrs) -> io::Result<()> {
        let mut msg = ifinfomsg(index, flags, change);
        msg.extend_from_slice(&a.0);
        self.socket.request(RTM_NEWLINK, 0, &msg).map(drop)
    }

    pub(crate) fn change_flags(&mut self, index: u32, flags: u32, mask: u32) -> io::Result<()> {
        self.set_link(index, flags, mask, &Attrs::new())
    }

    pub fn set_up(&mut self, index: u32, up: bool) -> io::Result<()> {
        self.set_link(index, if up { IFF_UP } else { 0 }, IFF_UP, &Attrs::new())
    }

    pub fn set_mac(&mut self, index: u32, mac: MacAddr) -> io::Result<()> {
        let mut a = Attrs::new();
        a.bytes(IFLA_ADDRESS, &mac.0);
        self.set_link(index, 0, 0, &a)
    }

    pub fn set_mtu(&mut self, index: u32, mtu: u32) -> io::Result<()> {
        let mut a = Attrs::new();
        a.u32(IFLA_MTU, mtu);
        self.set_link(index, 0, 0, &a)
    }

    /// Adds a /64 link-scope address with no duplicate address detection,
    /// replacing it if it's there (and tentative) already.
    pub fn add_link_local_nodad(&mut self, index: u32, addr: Ipv6Addr) -> io::Result<()> {
        let mut msg = ifaddrmsg(index, IFA_F_NODAD as u8);
        let mut a = Attrs::new();
        a.bytes(IFA_LOCAL, &addr.octets())
            .bytes(IFA_ADDRESS, &addr.octets())
            .u32(IFA_FLAGS, IFA_F_NODAD);
        msg.extend_from_slice(&a.0);
        self.socket
            .request(RTM_NEWADDR, NLM_F_CREATE | NLM_F_REPLACE, &msg)
            .map(drop)
    }

    pub fn del_addr(&mut self, index: u32, addr: Ipv6Addr) -> io::Result<()> {
        let mut msg = ifaddrmsg(index, 0);
        let mut a = Attrs::new();
        a.bytes(IFA_LOCAL, &addr.octets())
            .bytes(IFA_ADDRESS, &addr.octets());
        msg.extend_from_slice(&a.0);
        self.socket.request(RTM_DELADDR, 0, &msg).map(drop)
    }

    /// NET-2: a permanent neighbour entry for an AWDL peer, `addr` at
    /// `mac`, so nothing waits on neighbour discovery over the air.
    pub fn add_neighbour(&mut self, index: u32, addr: Ipv6Addr, mac: MacAddr) -> io::Result<()> {
        self.pin_neighbour(index, addr, mac, NLM_F_CREATE | NLM_F_REPLACE)
    }

    /// The same, but only where nobody has a neighbour at `addr` yet, and
    /// says whether the entry was made. An address the kernel is still
    /// resolving, or couldn't resolve, maps to nothing and is free. The kernel
    /// can't look and replace in one go, so this and
    /// [`release_neighbour`](Rtnl::release_neighbour) are for an interface
    /// nobody else puts neighbours on.
    pub fn claim_neighbour(
        &mut self,
        index: u32,
        addr: Ipv6Addr,
        mac: MacAddr,
    ) -> io::Result<bool> {
        match self.pin_neighbour(index, addr, mac, NLM_F_CREATE | NLM_F_EXCL) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| true),
        }
        if !self.neighbour_free(index, addr)? {
            return Ok(false);
        }
        self.pin_neighbour(index, addr, mac, NLM_F_REPLACE)
            .map(|()| true)
    }

    /// Has `addr` lead to `mac` on an interface others put neighbours on too,
    /// unless it leads somewhere already. Whose an entry is can change after
    /// any look at it, so rtnetlink only makes one here where there is none,
    /// and never writes to or deletes one: the kernel has to be the one to
    /// drop ours. `NUD_NOARP` lets it, when it wants the room or the carrier
    /// goes, and until then works like a permanent entry.
    ///
    /// One the kernel is asking about is answered through [`ndisc`] instead.
    /// It then checks that answer now and then, which fails as neighbour
    /// discovery doesn't cross `awdl0`, unless this is called every few
    /// seconds while the peer is heard.
    pub fn offer_neighbour(&mut self, index: u32, addr: Ipv6Addr, mac: MacAddr) -> io::Result<()> {
        match self.neighbour(index, addr)? {
            None => self.create_neighbour(index, addr, mac),
            Some(entry) if unresolved(&entry) => {
                // From here on it's heard of when somebody puts one in.
                let mut listener = Listener::open(index, addr)?;
                match self.neighbour(index, addr)? {
                    Some(entry) if unresolved(&entry) => {
                        resolve_neighbour(&mut listener, mac, &entry)
                    }
                    _ => Ok(()),
                }
            }
            Some(entry) if state(&entry) & NUD_CHECKED != 0 && leads_to(&entry, mac) => {
                ndisc::confirm(index, addr)
            }
            Some(_) => Ok(()),
        }
    }

    /// Makes an entry the kernel can drop, only where there is none.
    fn create_neighbour(&mut self, index: u32, addr: Ipv6Addr, mac: MacAddr) -> io::Result<()> {
        let flags = NLM_F_CREATE | NLM_F_EXCL;
        match self.put_neighbour(index, addr, mac, NUD_NOARP, None, flags) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            made => made,
        }
    }

    /// Whether [`claim_neighbour`](Rtnl::claim_neighbour) would find `addr`
    /// free.
    pub fn neighbour_free(&mut self, index: u32, addr: Ipv6Addr) -> io::Result<bool> {
        let entry = self.neighbour(index, addr)?;
        Ok(entry.is_none_or(|entry| unresolved(&entry)))
    }

    /// The kernel's `ndmsg` and attributes for the neighbour at `addr`, if
    /// there is one.
    fn neighbour(&mut self, index: u32, addr: Ipv6Addr) -> io::Result<Option<Vec<u8>>> {
        let mut msg = ndmsg(index, 0);
        let mut a = Attrs::new();
        a.bytes(NDA_DST, &addr.octets());
        msg.extend_from_slice(&a.0);
        let replies = match self.socket.request(RTM_GETNEIGH, 0, &msg) {
            Err(error) if is_gone(&error) => return Ok(None),
            replies => replies?,
        };
        replies
            .into_iter()
            .find(|reply| reply.ty == RTM_NEWNEIGH && reply.payload.len() >= NDMSG)
            .map(|reply| Some(reply.payload))
            .ok_or_else(|| io::Error::other("the kernel didn't describe the neighbour"))
    }

    /// Takes out what [`claim_neighbour`](Rtnl::claim_neighbour) made, also
    /// in a process before this one, and leaves anybody else's entry.
    pub fn release_neighbour(
        &mut self,
        index: u32,
        addr: Ipv6Addr,
        mac: MacAddr,
    ) -> io::Result<()> {
        let ours = self.neighbour(index, addr)?.is_some_and(|entry| {
            attr(&entry[NDMSG..], NDA_PROTOCOL) == Some(&[FLEA]) && leads_to(&entry, mac)
        });
        if ours {
            self.del_neighbour(index, addr)?;
        }
        Ok(())
    }

    fn pin_neighbour(
        &mut self,
        index: u32,
        addr: Ipv6Addr,
        mac: MacAddr,
        flags: u16,
    ) -> io::Result<()> {
        self.put_neighbour(index, addr, mac, NUD_PERMANENT, Some(FLEA), flags)
    }

    fn put_neighbour(
        &mut self,
        index: u32,
        addr: Ipv6Addr,
        mac: MacAddr,
        state: u16,
        mark: Option<u8>,
        flags: u16,
    ) -> io::Result<()> {
        let mut msg = ndmsg(index, state);
        let mut a = Attrs::new();
        a.bytes(NDA_DST, &addr.octets()).bytes(NDA_LLADDR, &mac.0);
        if let Some(mark) = mark {
            a.u8(NDA_PROTOCOL, mark);
        }
        msg.extend_from_slice(&a.0);
        self.socket.request(RTM_NEWNEIGH, flags, &msg).map(drop)
    }

    /// Takes a neighbour entry out. One that's gone already, by itself or
    /// with its interface, is out.
    pub fn del_neighbour(&mut self, index: u32, addr: Ipv6Addr) -> io::Result<()> {
        let mut msg = ndmsg(index, 0);
        let mut a = Attrs::new();
        a.bytes(NDA_DST, &addr.octets());
        msg.extend_from_slice(&a.0);
        match self.socket.request(RTM_DELNEIGH, 0, &msg) {
            Err(error) if !is_gone(&error) => Err(error),
            _ => Ok(()),
        }
    }
}

/// Whether the entry in `ndmsg` maps to nothing, as the kernel is still asking
/// around or got no answer.
fn unresolved(ndmsg: &[u8]) -> bool {
    state(ndmsg) & (NUD_INCOMPLETE | NUD_FAILED) != 0
}

/// Whether the entry in `ndmsg` maps to a MAC, which it then names.
pub(super) fn resolved(ndmsg: &[u8]) -> bool {
    state(ndmsg) & NUD_VALID != 0
}

fn state(ndmsg: &[u8]) -> u16 {
    u16_at(ndmsg, NDM_STATE)
}

pub(super) fn leads_to(ndmsg: &[u8], mac: MacAddr) -> bool {
    attr(&ndmsg[NDMSG..], NDA_LLADDR) == Some(&mac.0)
}

pub(super) fn is_router(ndmsg: &[u8]) -> bool {
    ndmsg[NDM_FLAGS] & NTF_ROUTER != 0
}

/// Gives `entry`, which the kernel is asking about or gave up on, its answer.
/// The listener is older than that look at the entry.
fn resolve_neighbour(listener: &mut Listener, mac: MacAddr, entry: &[u8]) -> io::Result<()> {
    let Listener { index, addr, .. } = *listener;
    if state(entry) & NUD_FAILED != 0 {
        // It takes no answer before it has asked.
        ndisc::ask(index, addr)?;
    }
    listener.answer(mac, is_router(entry))?;
    ndisc::confirm(index, addr)
}

/// The neighbour isn't there, or its interface isn't.
fn is_gone(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ENODEV))
}

fn ndmsg(index: u32, state: u16) -> Vec<u8> {
    let mut v = vec![AF_INET6, 0, 0, 0];
    v.extend_from_slice(&(index as i32).to_ne_bytes());
    v.extend_from_slice(&state.to_ne_bytes());
    v.extend_from_slice(&[0, 0]); // flags, type
    v
}

fn ifinfomsg(index: u32, flags: u32, change: u32) -> Vec<u8> {
    let mut v = vec![AF_UNSPEC, 0, 0, 0];
    v.extend_from_slice(&(index as i32).to_ne_bytes());
    v.extend_from_slice(&flags.to_ne_bytes());
    v.extend_from_slice(&change.to_ne_bytes());
    v
}

fn ifaddrmsg(index: u32, flags: u8) -> Vec<u8> {
    let mut v = vec![AF_INET6, 64, flags, RT_SCOPE_LINK];
    v.extend_from_slice(&index.to_ne_bytes());
    v
}

#[cfg(test)]
#[path = "rtnl_tests.rs"]
mod tests;
