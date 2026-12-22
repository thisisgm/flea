//! DNS-SD over mDNS for `_airdrop._tcp` (section 5): a strict DNS message codec,
//! the records a receiver publishes, and sans-IO responder and browser
//! logic. Time is passed in, never read.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

pub const MDNS_PORT: u16 = 5353;
pub const MDNS_GROUP: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);

/// RFC 6762 section 17: the largest message, on any link.
pub const MAX_MESSAGE: usize = 9000;

const SERVICE: [&str; 3] = ["_airdrop", "_tcp", "local"];

/// MDNS-5: URL | MIXED_TYPES | DISCOVER_MAYBE. Without URL, iOS 26.7.1
/// offers a link as a `.webloc` it never uploads. No DVZip (0x002) receive
/// is claimed until it's proven against Apple senders.
pub const RECEIVER_FLAGS: u32 = 0x089;
pub const SUPPORTS_URL: u32 = 0x001;
pub const SUPPORTS_DVZIP: u32 = 0x002;
pub const SUPPORTS_PIPELINING: u32 = 0x004;
pub const SUPPORTS_MIXED_TYPES: u32 = 0x008;

pub mod rtype {
    pub const A: u16 = 1;
    pub const PTR: u16 = 12;
    pub const TXT: u16 = 16;
    pub const AAAA: u16 = 28;
    pub const SRV: u16 = 33;
    pub const NSEC: u16 = 47;
    pub const ANY: u16 = 255;
}

const CLASS_IN: u16 = 1;
/// The class's top bit: cache-flush on a record, unicast-response (QU) on a
/// question.
const CLASS_TOP: u16 = 0x8000;

/// RFC 6762 section 10: host records live 120 s, others 75 minutes.
const HOST_TTL: u32 = 120;
const OTHER_TTL: u32 = 4500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bad DNS message: {}", self.0)
    }
}

impl std::error::Error for Error {}

/// A domain name as labels. Comparison ignores ASCII case (RFC 6762 section 16).
#[derive(Debug, Clone, Default)]
pub struct Name(pub Vec<String>);

impl Name {
    pub fn new(labels: &[&str]) -> Self {
        Name(labels.iter().map(|l| l.to_string()).collect())
    }

    pub fn service() -> Self {
        Name::new(&SERVICE)
    }

    pub fn instance(instance: &str) -> Self {
        let mut labels = vec![instance];
        labels.extend_from_slice(&SERVICE);
        Name::new(&labels)
    }

    pub fn host(host: &str) -> Self {
        Name::new(&[host, "local"])
    }

    /// The instance label, if this is `<instance>._airdrop._tcp.local`.
    pub fn instance_label(&self) -> Option<&str> {
        (self.0.len() == 4 && Name(self.0[1..].to_vec()) == Name::service())
            .then(|| self.0[0].as_str())
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

impl Eq for Name {}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.", self.0.join("."))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RData {
    Ptr(Name),
    Srv {
        priority: u16,
        weight: u16,
        port: u16,
        target: Name,
    },
    Txt(Vec<Vec<u8>>),
    Aaaa(Ipv6Addr),
    Other(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub name: Name,
    pub rtype: u16,
    pub cache_flush: bool,
    pub ttl: u32,
    pub data: RData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub name: Name,
    pub qtype: u16,
    /// QU: the asker would like a unicast reply.
    pub unicast: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub id: u16,
    pub response: bool,
    pub questions: Vec<Question>,
    pub answers: Vec<Record>,
    pub authority: Vec<Record>,
    pub additional: Vec<Record>,
}

impl Message {
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_MESSAGE {
            return Err(Error("too long"));
        }
        let mut r = Reader { bytes, pos: 12 };
        if bytes.len() < 12 {
            return Err(Error("too short"));
        }
        let u16_at = |i: usize| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
        let flags = u16_at(2);
        // Opcode 0 only, and nothing truncated.
        if flags & 0x7800 != 0 {
            return Err(Error("not a standard query or response"));
        }
        let counts = [u16_at(4), u16_at(6), u16_at(8), u16_at(10)];
        // Every question takes at least 5 bytes, every record 11.
        if counts[0] as usize * 5
            + (counts[1] as usize + counts[2] as usize + counts[3] as usize) * 11
            > bytes.len()
        {
            return Err(Error("counts exceed the message"));
        }
        let mut message = Message {
            id: u16_at(0),
            response: flags & 0x8000 != 0,
            ..Message::default()
        };
        for _ in 0..counts[0] {
            let name = r.name()?;
            let qtype = r.u16()?;
            let class = r.u16()?;
            message.questions.push(Question {
                name,
                qtype,
                unicast: class & CLASS_TOP != 0,
            });
        }
        for (count, section) in [
            (counts[1], &mut message.answers),
            (counts[2], &mut message.authority),
            (counts[3], &mut message.additional),
        ] {
            for _ in 0..count {
                section.push(r.record()?);
            }
        }
        Ok(message)
    }

    /// Encodes without name compression, which is always valid.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(512);
        out.extend_from_slice(&self.id.to_be_bytes());
        // A response is authoritative (RFC 6762 section 18.4).
        let flags: u16 = if self.response { 0x8400 } else { 0 };
        out.extend_from_slice(&flags.to_be_bytes());
        for n in [
            self.questions.len(),
            self.answers.len(),
            self.authority.len(),
            self.additional.len(),
        ] {
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        for q in &self.questions {
            encode_name(&q.name, &mut out);
            out.extend_from_slice(&q.qtype.to_be_bytes());
            let class = CLASS_IN | if q.unicast { CLASS_TOP } else { 0 };
            out.extend_from_slice(&class.to_be_bytes());
        }
        for r in self
            .answers
            .iter()
            .chain(&self.authority)
            .chain(&self.additional)
        {
            encode_name(&r.name, &mut out);
            out.extend_from_slice(&r.rtype.to_be_bytes());
            let class = CLASS_IN | if r.cache_flush { CLASS_TOP } else { 0 };
            out.extend_from_slice(&class.to_be_bytes());
            out.extend_from_slice(&r.ttl.to_be_bytes());
            let start = out.len();
            out.extend_from_slice(&[0, 0]);
            match &r.data {
                RData::Ptr(name) => encode_name(name, &mut out),
                RData::Srv {
                    priority,
                    weight,
                    port,
                    target,
                } => {
                    out.extend_from_slice(&priority.to_be_bytes());
                    out.extend_from_slice(&weight.to_be_bytes());
                    out.extend_from_slice(&port.to_be_bytes());
                    encode_name(target, &mut out);
                }
                RData::Txt(strings) => {
                    for s in strings {
                        out.push(s.len() as u8);
                        out.extend_from_slice(s);
                    }
                    if strings.is_empty() {
                        out.push(0);
                    }
                }
                RData::Aaaa(addr) => out.extend_from_slice(&addr.octets()),
                RData::Other(data) => out.extend_from_slice(data),
            }
            let len = (out.len() - start - 2) as u16;
            out[start..start + 2].copy_from_slice(&len.to_be_bytes());
        }
        out
    }

    fn records(&self) -> impl Iterator<Item = &Record> {
        self.answers.iter().chain(&self.additional)
    }
}

fn encode_name(name: &Name, out: &mut Vec<u8>) {
    for label in &name.0 {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

#[cfg(test)]
mod tests;

mod reader;
use reader::Reader;
mod name;
use name::read_name;
mod service;
pub use service::{negative_host, service_id, Announcer, Burst, Service};
mod browse;
#[cfg(test)]
use browse::MAX_TTL;
pub use browse::{BrowseEvent, Browser, Found, Reply};
