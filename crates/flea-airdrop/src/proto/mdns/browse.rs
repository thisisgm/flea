use super::*;

/// A responder's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub message: Vec<u8>,
    /// Send it back to the asker rather than to the group.
    pub unicast: bool,
}

/// A receiver a browser found: its SRV and AAAA resolved (MDNS-6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub instance: String,
    pub host: String,
    pub port: u16,
    pub addr: Ipv6Addr,
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseEvent {
    /// A receiver resolved, or its address, port or flags changed.
    Found(Found),
    /// Its announcement was withdrawn or expired.
    Lost(String),
}

#[derive(Debug, Clone)]
struct Cached<T> {
    value: T,
    expires: Instant,
}

#[derive(Debug, Default)]
struct Instance {
    ptr: Option<Instant>,
    srv: Option<Cached<(Name, u16)>>,
    txt: Option<Cached<u32>>,
    reported: Option<Found>,
}

/// Most instances and hosts tracked, so a flood of announcements can't grow
/// the cache without bound.
const MAX_CACHE: usize = 256;
/// Longest a record is cached, whatever TTL it claims: RFC 6762's TTL for
/// host records. The browser queries at least every `MAX_QUERY_INTERVAL`, so
/// a peer that's still there refreshes its records long before this, and a
/// flood of announcements can't hold the cache for long (SEC-11).
pub(super) const MAX_TTL: Duration = Duration::from_secs(120);

const FIRST_QUERY: Duration = Duration::from_millis(20);
const MAX_QUERY_INTERVAL: Duration = Duration::from_secs(10);

/// Browses `_airdrop._tcp` (MDNS-6).
#[derive(Debug)]
pub struct Browser {
    instances: BTreeMap<String, Instance>,
    hosts: Vec<(Name, Cached<Ipv6Addr>)>,
    events: VecDeque<BrowseEvent>,
    next_query: Instant,
    interval: Duration,
}

impl Browser {
    pub fn new(now: Instant) -> Self {
        Browser {
            instances: BTreeMap::new(),
            hosts: Vec::new(),
            events: VecDeque::new(),
            next_query: now + FIRST_QUERY,
            interval: Duration::from_secs(1),
        }
    }

    pub fn poll_event(&mut self) -> Option<BrowseEvent> {
        self.events.pop_front()
    }

    /// When [`Browser::on_timer`] next needs calling.
    pub fn next_timer(&self) -> Instant {
        let expiries = self.instances.values().flat_map(|i| {
            [
                i.ptr,
                i.srv.as_ref().map(|c| c.expires),
                i.txt.as_ref().map(|c| c.expires),
            ]
            .into_iter()
            .flatten()
        });
        let hosts = self.hosts.iter().map(|(_, c)| c.expires);
        expiries.chain(hosts).fold(self.next_query, Instant::min)
    }

    /// Expires stale records, and returns a query to multicast if one is due.
    pub fn on_timer(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.expire(now);
        if now < self.next_query {
            return None;
        }
        self.next_query = now + self.interval;
        self.interval = (self.interval * 2).min(MAX_QUERY_INTERVAL);
        Some(self.query())
    }

    pub(super) fn query(&self) -> Vec<u8> {
        let mut questions = vec![Question {
            name: Name::service(),
            qtype: rtype::PTR,
            unicast: false,
        }];
        for (label, i) in &self.instances {
            if i.srv.is_none() || i.txt.is_none() {
                questions.push(Question {
                    name: Name::instance(label),
                    qtype: rtype::ANY,
                    unicast: false,
                });
            }
            if let Some(srv) = &i.srv
                && !self.hosts.iter().any(|(h, _)| *h == srv.value.0)
            {
                questions.push(Question {
                    name: srv.value.0.clone(),
                    qtype: rtype::AAAA,
                    unicast: false,
                });
            }
        }
        Message {
            questions,
            ..Message::default()
        }
        .encode()
    }

    /// Takes in the records of a received response.
    pub fn handle(&mut self, message: &Message, now: Instant) {
        if !message.response {
            return;
        }
        let expires = |ttl: u32| {
            // RFC 6762 section 10.1: a goodbye means gone in one second.
            now + if ttl == 0 {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(ttl as u64).min(MAX_TTL)
            }
        };
        for r in message.records() {
            match &r.data {
                RData::Ptr(target) if r.name == Name::service() => {
                    let Some(label) = target.instance_label() else {
                        continue;
                    };
                    if let Some(i) = self.instance(label) {
                        i.ptr = Some(expires(r.ttl));
                    }
                }
                RData::Srv { port, target, .. } => {
                    let Some(label) = r.name.instance_label() else {
                        continue;
                    };
                    if let Some(i) = self.instance(label) {
                        i.srv = Some(Cached {
                            value: (target.clone(), *port),
                            expires: expires(r.ttl),
                        });
                    }
                }
                RData::Txt(strings) => {
                    let Some(label) = r.name.instance_label() else {
                        continue;
                    };
                    let flags = strings
                        .iter()
                        .find_map(|s| {
                            std::str::from_utf8(s)
                                .ok()?
                                .strip_prefix("flags=")?
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0);
                    if let Some(i) = self.instance(label) {
                        i.txt = Some(Cached {
                            value: flags,
                            expires: expires(r.ttl),
                        });
                    }
                }
                // AirDrop peers are reached on a link-local address (NET-2),
                // so no other address is ever connected to.
                RData::Aaaa(addr) if is_link_local(addr) => {
                    let cached = Cached {
                        value: *addr,
                        expires: expires(r.ttl),
                    };
                    match self.hosts.iter().position(|(h, _)| *h == r.name) {
                        Some(i) => self.hosts[i].1 = cached,
                        None if self.hosts.len() < MAX_CACHE => {
                            self.hosts.push((r.name.clone(), cached))
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
        self.expire(now);
    }

    /// The cache entry for an instance, if there's room for it.
    fn instance(&mut self, label: &str) -> Option<&mut Instance> {
        if !self.instances.contains_key(label) && self.instances.len() >= MAX_CACHE {
            return None;
        }
        Some(self.instances.entry(label.to_string()).or_default())
    }

    pub(super) fn expire(&mut self, now: Instant) {
        self.hosts.retain(|(_, c)| c.expires > now);
        let hosts = &self.hosts;
        let events = &mut self.events;
        self.instances.retain(|label, i| {
            if i.srv.as_ref().is_some_and(|c| c.expires <= now) {
                i.srv = None;
            }
            if i.txt.as_ref().is_some_and(|c| c.expires <= now) {
                i.txt = None;
            }
            let alive = i.ptr.is_some_and(|t| t > now);
            let resolved = alive
                .then(|| {
                    let srv = i.srv.as_ref()?;
                    let (target, port) = &srv.value;
                    let (_, addr) = hosts.iter().find(|(h, _)| h == target)?;
                    Some(Found {
                        instance: label.clone(),
                        host: target.0.first().cloned().unwrap_or_default(),
                        port: *port,
                        addr: addr.value,
                        flags: i.txt.as_ref().map_or(0, |c| c.value),
                    })
                })
                .flatten();
            match (&resolved, &i.reported) {
                (Some(found), reported) if reported.as_ref() != Some(found) => {
                    events.push_back(BrowseEvent::Found(found.clone()));
                    i.reported = resolved;
                }
                (None, Some(_)) if !alive => {
                    events.push_back(BrowseEvent::Lost(label.clone()));
                    i.reported = None;
                }
                _ => {}
            }
            alive || i.srv.is_some() || i.txt.is_some()
        });
    }
}

fn is_link_local(addr: &Ipv6Addr) -> bool {
    addr.segments()[0] & 0xffc0 == 0xfe80
}
