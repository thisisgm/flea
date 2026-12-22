use super::*;

/// 12 lowercase hex digits from 6 random bytes (MDNS-1).
pub fn service_id(random: [u8; 6]) -> String {
    random.iter().map(|b| format!("{b:02x}")).collect()
}

/// The NSEC data saying a host has an AAAA record and no other (RFC 6762
/// section 6.1): the name again, then the bitmap of the types it has.
pub fn negative_host(host: &Name) -> Vec<u8> {
    let mut data = Vec::new();
    encode_name(host, &mut data);
    // Window 0, 4 bytes of it, and the bit for type 28.
    data.extend_from_slice(&[0, 4, 0, 0, 0, 0x08]);
    data
}

/// A receiver's `_airdrop._tcp` service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// The service ID, the instance name (MDNS-1, MDNS-3).
    pub instance: String,
    /// The host label; the SRV target is `<host>.local.`.
    pub host: String,
    pub port: u16,
    /// The interface's link-local address.
    pub addr: Ipv6Addr,
    pub flags: u32,
}

impl Service {
    /// PTR, SRV, TXT and AAAA: what the responder publishes and what goes in
    /// the radio's Service Response TLV (MDNS-2).
    pub fn records(&self) -> Vec<Record> {
        let instance = Name::instance(&self.instance);
        let host = Name::host(&self.host);
        vec![
            Record {
                name: Name::service(),
                rtype: rtype::PTR,
                cache_flush: false,
                ttl: OTHER_TTL,
                data: RData::Ptr(instance.clone()),
            },
            Record {
                name: instance.clone(),
                rtype: rtype::SRV,
                cache_flush: true,
                ttl: OTHER_TTL,
                data: RData::Srv {
                    priority: 0,
                    weight: 0,
                    port: self.port,
                    target: host.clone(),
                },
            },
            Record {
                name: instance,
                rtype: rtype::TXT,
                cache_flush: true,
                ttl: OTHER_TTL,
                data: RData::Txt(vec![format!("flags={}", self.flags).into_bytes()]),
            },
            Record {
                name: host,
                rtype: rtype::AAAA,
                cache_flush: true,
                ttl: HOST_TTL,
                data: RData::Aaaa(self.addr),
            },
        ]
    }

    /// What answers a question about the host's IPv4 address: it has none.
    /// Apple devices ask for both, and wait for an answer to each.
    fn no_ipv4(&self) -> Record {
        let host = Name::host(&self.host);
        Record {
            data: RData::Other(negative_host(&host)),
            name: host,
            rtype: rtype::NSEC,
            cache_flush: true,
            ttl: HOST_TTL,
        }
    }

    /// An unsolicited response with every record (RFC 6762 section 8.3).
    pub fn announcement(&self) -> Vec<u8> {
        Message {
            response: true,
            answers: self.records(),
            ..Message::default()
        }
        .encode()
    }

    /// The same records with TTL 0, withdrawing them (RFC 6762 section 10.1).
    pub fn goodbye(&self) -> Vec<u8> {
        let mut answers = self.records();
        for r in &mut answers {
            r.ttl = 0;
        }
        Message {
            response: true,
            answers,
            ..Message::default()
        }
        .encode()
    }

    /// The reply to a query, if it asks about this service. `legacy` is a
    /// query from a port other than 5353, which gets a unicast reply that
    /// echoes its ID and questions (RFC 6762 section 6.7).
    pub fn answer(&self, query: &Message, legacy: bool) -> Option<Reply> {
        if query.response {
            return None;
        }
        let records = self.records();
        let no_ipv4 = self.no_ipv4();
        let [ptr, srv, txt, aaaa] = [0, 1, 2, 3].map(|i| &records[i]);
        let mut answers: Vec<&Record> = Vec::new();
        let mut additional: Vec<&Record> = Vec::new();
        let wants = |q: &Question, t: u16| q.qtype == t || q.qtype == rtype::ANY;
        for q in &query.questions {
            if q.name == ptr.name && wants(q, rtype::PTR) {
                // RFC 6762 section 7.1: skip what the asker already knows, with at
                // least half its TTL left.
                let known = query
                    .answers
                    .iter()
                    .any(|k| k.name == ptr.name && k.data == ptr.data && k.ttl >= ptr.ttl / 2);
                if !known {
                    answers.push(ptr);
                    additional.extend([srv, txt, aaaa]);
                }
            }
            if q.name == srv.name {
                if wants(q, rtype::SRV) {
                    answers.push(srv);
                    additional.push(aaaa);
                }
                if wants(q, rtype::TXT) {
                    answers.push(txt);
                }
            }
            if q.name == aaaa.name && wants(q, rtype::AAAA) {
                answers.push(aaaa);
            }
            if q.name == aaaa.name && q.qtype == rtype::A {
                answers.push(&no_ipv4);
                additional.push(aaaa);
            }
        }
        if answers.is_empty() {
            return None;
        }
        let dedup = |list: Vec<&Record>, exclude: &[Record]| -> Vec<Record> {
            let mut out: Vec<Record> = Vec::new();
            for r in list {
                if !out.contains(r) && !exclude.contains(r) {
                    out.push(r.clone());
                }
            }
            out
        };
        let mut answers = dedup(answers, &[]);
        let mut additional = dedup(additional, &answers);
        let unicast = legacy || query.questions.iter().all(|q| q.unicast);
        if legacy {
            // RFC 6762 section 6.7: no cache-flush bits, TTLs of at most 10 s.
            for r in answers.iter_mut().chain(&mut additional) {
                r.cache_flush = false;
                r.ttl = r.ttl.min(10);
            }
        }
        Some(Reply {
            message: Message {
                id: if legacy { query.id } else { 0 },
                response: true,
                questions: if legacy {
                    query.questions.clone()
                } else {
                    Vec::new()
                },
                answers,
                authority: Vec::new(),
                additional,
            }
            .encode(),
            unicast,
        })
    }
}

/// Repeated unsolicited announcements, for a radio that doesn't carry the
/// records in its Service Response TLV (MDNS-7). The radio layer picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Burst {
    /// Copies per burst.
    pub count: u32,
    /// Between copies.
    pub interval: Duration,
    /// From the end of one burst to the start of the next.
    pub pause: Duration,
}

/// When a responder sends its unsolicited announcement: twice, a second
/// apart (RFC 6762 section 8.3), or in a [`Burst`] for as long as it runs.
#[derive(Debug, Clone)]
pub struct Announcer {
    burst: Option<Burst>,
    next: Option<Instant>,
    sent: u32,
}

impl Announcer {
    pub fn new(burst: Option<Burst>, now: Instant) -> Self {
        Announcer {
            // A burst of nothing announces once a pause, not never.
            burst: burst.map(|b| Burst {
                count: b.count.max(1),
                ..b
            }),
            next: Some(now),
            sent: 0,
        }
    }

    /// When [`Announcer::on_timer`] next needs calling, if ever.
    pub fn next_timer(&self) -> Option<Instant> {
        self.next
    }

    /// Whether to send the announcement now.
    pub fn on_timer(&mut self, now: Instant) -> bool {
        match self.next {
            Some(at) if now >= at => {}
            _ => return false,
        }
        self.sent += 1;
        self.next = match self.burst {
            None if self.sent < 2 => Some(now + Duration::from_secs(1)),
            None => None,
            Some(b) if self.sent.is_multiple_of(b.count) => Some(now + b.pause),
            Some(b) => Some(now + b.interval),
        };
        true
    }
}
