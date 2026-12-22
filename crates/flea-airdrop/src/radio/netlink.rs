//! Netlink, as much of it as the radio needs: request and response over a
//! socket, attributes in and out, and generic netlink's family lookup.
//! [`nl80211`](crate::radio::nl80211) and [`rtnl`](crate::radio::rtnl) build on it.
//!
//! Requests are synchronous. Each one waits for its acknowledgement, or for
//! the end of its dump, with a receive timeout so a kernel that never
//! answers can't hang the caller.

use std::io;
use std::time::Duration;

use socket2::{Domain, Protocol, SockAddr, SockAddrStorage, Socket as RawSocket, Type};

pub const NLM_F_REQUEST: u16 = 0x1;
pub const NLM_F_ACK: u16 = 0x4;
pub const NLM_F_DUMP: u16 = 0x300;
/// RTM_NEWLINK and RTM_NEWADDR: create, or replace what's there.
pub const NLM_F_CREATE: u16 = 0x400;
pub const NLM_F_EXCL: u16 = 0x200;
pub const NLM_F_REPLACE: u16 = 0x100;

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const HEADER: usize = 16;

mod events;

const NLA_F_NESTED: u16 = 0x8000;
const NLA_TYPE_MASK: u16 = 0x3fff;

/// How long a request waits for the kernel.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Whether a request that failed is known to have changed nothing. Only these
/// codes of the kernel's say so: the firmware answered no, or the kernel never
/// got to it. brcmfmac has any other one after the firmware did what was
/// asked too: `ENOMEM`, `ENOBUFS` or the socket's own when it can't pass the
/// answer on, `EINVAL` or `EBADF` when that isn't the one it waited for, and
/// `EIO`, `ETIMEDOUT` or a signal's when none came.
pub fn refused(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(
            libc::EBADE
                | libc::EEXIST
                | libc::ENOENT
                | libc::ENODEV
                | libc::EOPNOTSUPP
                | libc::EPERM
                | libc::EACCES
        )
    )
}

/// An error of the socket's own, without the code that would make it the
/// kernel's answer.
fn unanswered(error: io::Error) -> io::Error {
    io::Error::new(error.kind(), error)
}

/// A netlink socket of one protocol.
pub struct Socket {
    fd: RawSocket,
    seq: u32,
    buf: Vec<u8>,
}

/// One message of a response: its type and what follows the header.
#[derive(Debug, Clone)]
pub struct Message {
    pub ty: u16,
    pub payload: Vec<u8>,
}

impl Socket {
    pub fn new(protocol: i32) -> io::Result<Socket> {
        Socket::bound(protocol, 0)
    }

    /// One that also gets what the kernel sends these multicast groups.
    fn bound(protocol: i32, groups: u32) -> io::Result<Socket> {
        let fd = RawSocket::new(
            Domain::from(libc::AF_NETLINK),
            Type::RAW,
            Some(Protocol::from(protocol)),
        )?;
        fd.bind(&kernel(groups))?;
        fd.connect(&kernel(0))?;
        fd.set_read_timeout(Some(TIMEOUT))?;
        Ok(Socket {
            fd,
            seq: 0,
            buf: vec![0; 64 * 1024],
        })
    }

    /// Sends one request and collects the response: every message of a dump
    /// (`NLM_F_DUMP`), or the replies before the acknowledgement. A negative
    /// errno from the kernel comes back as that error, and nothing else does
    /// (see [`refused`]).
    pub fn request(&mut self, ty: u16, flags: u16, payload: &[u8]) -> io::Result<Vec<Message>> {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        let dump = flags & NLM_F_DUMP == NLM_F_DUMP;
        let flags = flags | NLM_F_REQUEST | if dump { 0 } else { NLM_F_ACK };
        let mut msg = Vec::with_capacity(HEADER + payload.len());
        msg.extend_from_slice(&((HEADER + payload.len()) as u32).to_ne_bytes());
        msg.extend_from_slice(&ty.to_ne_bytes());
        msg.extend_from_slice(&flags.to_ne_bytes());
        msg.extend_from_slice(&seq.to_ne_bytes());
        msg.extend_from_slice(&0u32.to_ne_bytes());
        msg.extend_from_slice(payload);
        self.fd.send(&msg).map_err(unanswered)?;

        let mut out = Vec::new();
        loop {
            let n = match std::io::Read::read(&mut &self.fd, &mut self.buf) {
                Ok(n) => n,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the kernel didn't answer a netlink request",
                    ));
                }
                Err(error) => return Err(unanswered(error)),
            };
            let mut rest = &self.buf[..n];
            while rest.len() >= HEADER {
                let len = u32_at(rest, 0) as usize;
                if len < HEADER || len > rest.len() {
                    return Err(io::Error::other("a truncated netlink message"));
                }
                let mty = u16_at(rest, 4);
                let mseq = u32_at(rest, 8);
                let body = &rest[HEADER..len];
                rest = &rest[align(len).min(rest.len())..];
                if mseq != seq {
                    // A late answer to an earlier request that timed out.
                    continue;
                }
                match mty {
                    NLMSG_ERROR => {
                        return match body.first_chunk().map(|code| i32::from_ne_bytes(*code)) {
                            Some(0) => Ok(out),
                            Some(errno) => Err(io::Error::from_raw_os_error(-errno)),
                            None => Err(io::Error::other("a truncated netlink answer")),
                        };
                    }
                    NLMSG_DONE => return Ok(out),
                    // A reply, or one part of a dump; an acknowledgement or
                    // NLMSG_DONE ends the response either way.
                    _ => out.push(Message {
                        ty: mty,
                        payload: body.to_vec(),
                    }),
                }
            }
        }
    }
}

/// The kernel's address, with multicast groups to listen to.
fn kernel(groups: u32) -> SockAddr {
    // SAFETY: a zeroed sockaddr_nl uses the kernel endpoint after setting the family.
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;
    addr.nl_groups = groups;
    // SAFETY: sockaddr_nl fits, and storage is initialized by copying the address.
    unsafe {
        let mut storage = SockAddrStorage::zeroed();
        *storage.view_as::<libc::sockaddr_nl>() = addr;
        SockAddr::new(storage, size_of::<libc::sockaddr_nl>() as libc::socklen_t)
    }
}

pub fn align(n: usize) -> usize {
    (n + 3) & !3
}

pub fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_ne_bytes([b[at], b[at + 1]])
}

pub fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Attributes being built: `nlattr` headers and payloads, each padded to
/// four bytes.
#[derive(Debug, Default, Clone)]
pub struct Attrs(pub Vec<u8>);

impl Attrs {
    pub fn new() -> Attrs {
        Attrs::default()
    }

    pub fn bytes(&mut self, ty: u16, value: &[u8]) -> &mut Attrs {
        let len = 4 + value.len();
        self.0.extend_from_slice(&(len as u16).to_ne_bytes());
        self.0.extend_from_slice(&ty.to_ne_bytes());
        self.0.extend_from_slice(value);
        self.0.resize(align(self.0.len()), 0);
        self
    }

    pub fn u8(&mut self, ty: u16, v: u8) -> &mut Attrs {
        self.bytes(ty, &[v])
    }

    pub fn u16(&mut self, ty: u16, v: u16) -> &mut Attrs {
        self.bytes(ty, &v.to_ne_bytes())
    }

    pub fn u32(&mut self, ty: u16, v: u32) -> &mut Attrs {
        self.bytes(ty, &v.to_ne_bytes())
    }

    pub fn flag(&mut self, ty: u16) -> &mut Attrs {
        self.bytes(ty, &[])
    }

    /// A string with its terminating NUL, as the kernel's `NLA_NUL_STRING`
    /// and `NLA_STRING` policies both accept.
    pub fn str(&mut self, ty: u16, s: &str) -> &mut Attrs {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        self.bytes(ty, &v)
    }

    pub fn nested(&mut self, ty: u16, inner: &Attrs) -> &mut Attrs {
        self.bytes(ty | NLA_F_NESTED, &inner.0)
    }
}

/// The attributes in `buf`, as (type, payload), flags masked off. Stops at
/// the first malformed one.
pub fn attrs(buf: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = buf;
    std::iter::from_fn(move || {
        if rest.len() < 4 {
            return None;
        }
        let len = u16_at(rest, 0) as usize;
        let ty = u16_at(rest, 2) & NLA_TYPE_MASK;
        if len < 4 || len > rest.len() {
            return None;
        }
        let value = &rest[4..len];
        rest = &rest[align(len).min(rest.len())..];
        Some((ty, value))
    })
}

/// The first attribute of type `ty`.
pub fn attr(buf: &[u8], ty: u16) -> Option<&[u8]> {
    attrs(buf).find(|(t, _)| *t == ty).map(|(_, v)| v)
}

pub fn as_u8(v: &[u8]) -> Option<u8> {
    v.first().copied()
}

pub fn as_u16(v: &[u8]) -> Option<u16> {
    Some(u16::from_ne_bytes(v.get(..2)?.try_into().ok()?))
}

pub fn as_u32(v: &[u8]) -> Option<u32> {
    Some(u32::from_ne_bytes(v.get(..4)?.try_into().ok()?))
}

/// A string attribute, without its NUL.
pub fn as_str(v: &[u8]) -> Option<String> {
    let end = v.iter().position(|&b| b == 0).unwrap_or(v.len());
    String::from_utf8(v[..end].to_vec()).ok()
}

const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;

/// A generic netlink family, such as `nl80211`.
pub struct Genl {
    socket: Socket,
    family: u16,
}

impl Genl {
    pub fn open(name: &str) -> io::Result<Genl> {
        let mut socket = Socket::new(libc::NETLINK_GENERIC)?;
        let mut a = Attrs::new();
        a.str(CTRL_ATTR_FAMILY_NAME, name);
        let replies = socket.request(GENL_ID_CTRL, 0, &genl_payload(CTRL_CMD_GETFAMILY, &a))?;
        let family = replies
            .iter()
            .find_map(|m| attr(m.payload.get(4..)?, CTRL_ATTR_FAMILY_ID).and_then(as_u16))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no generic netlink family {name}"),
                )
            })?;
        Ok(Genl { socket, family })
    }

    /// A command and its replies' attributes.
    pub fn request(&mut self, cmd: u8, flags: u16, a: &Attrs) -> io::Result<Vec<Vec<u8>>> {
        let replies = self
            .socket
            .request(self.family, flags, &genl_payload(cmd, a))?;
        Ok(replies
            .into_iter()
            .filter(|m| m.ty == self.family)
            .map(|m| m.payload.get(4..).unwrap_or_default().to_vec())
            .collect())
    }
}

fn genl_payload(cmd: u8, a: &Attrs) -> Vec<u8> {
    let mut v = vec![cmd, 0, 0, 0];
    v.extend_from_slice(&a.0);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_round_trip() {
        let mut inner = Attrs::new();
        inner.flag(6);
        let mut a = Attrs::new();
        a.u32(3, 7).str(4, "mon0").u8(9, 1).nested(23, &inner);
        // Every attribute starts on four bytes.
        assert_eq!(a.0.len() % 4, 0);
        let got: Vec<_> = attrs(&a.0).collect();
        assert_eq!(got.len(), 4);
        assert_eq!(as_u32(got[0].1), Some(7));
        assert_eq!(as_str(got[1].1).as_deref(), Some("mon0"));
        assert_eq!(got[1].1.len(), 5, "with its NUL");
        assert_eq!(as_u8(got[2].1), Some(1));
        assert_eq!(got[3].0, 23, "the nested flag is masked off");
        assert_eq!(attrs(got[3].1).map(|(t, _)| t).collect::<Vec<_>>(), [6]);
    }

    #[test]
    fn malformed_attributes_end_the_walk() {
        let mut a = Attrs::new();
        a.u32(1, 1);
        let mut bytes = a.0.clone();
        // A header claiming more than there is.
        bytes.extend_from_slice(&[40, 0, 2, 0, 0, 0]);
        assert_eq!(attrs(&bytes).count(), 1);
    }

    #[test]
    fn nl80211_is_found_without_root() {
        // Every Linux kernel with cfg80211 has it; a container may not.
        match Genl::open("nl80211") {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => panic!("{e}"),
        }
        assert!(Genl::open("owly-no-such-family").is_err());
    }

    #[test]
    fn only_the_kernels_own_answer_is_a_refusal() {
        let code = io::Error::from_raw_os_error;
        for refusal in [libc::EEXIST, libc::EBADE, libc::EOPNOTSUPP, libc::ENODEV] {
            assert!(refused(&code(refusal)));
        }
        // The driver gave up on its device, with ERESTARTSYS for one.
        for unknown in [libc::EIO, libc::ETIMEDOUT, libc::EINTR, 512] {
            assert!(!refused(&code(unknown)));
        }
        // It had the device's answer, and couldn't pass it on or read it.
        for unknown in [libc::ENOMEM, libc::ENOBUFS, libc::EMSGSIZE, libc::EAGAIN] {
            assert!(!refused(&code(unknown)));
        }
        assert!(!refused(&code(libc::EINVAL)) && !refused(&code(libc::EBADF)));
        let overrun = unanswered(code(libc::ENOBUFS));
        assert!(!refused(&overrun) && !refused(&io::ErrorKind::TimedOut.into()));
        assert!(!refused(&io::Error::other("a truncated netlink message")));
        // One it does answer with a code, without root.
        let mut socket = Socket::new(libc::NETLINK_ROUTE).unwrap();
        assert!(refused(&socket.request(u16::MAX, 0, &[0; 16]).unwrap_err()));
    }
}
