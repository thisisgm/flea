//! The `/Discover`s a browse has out, to the services mDNS names and to the
//! peers only the radio hears, all under one limit.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddrV6;

use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::Instant;

use super::browse::{endpoint, peer_id, Peer};
use super::direct::{self, Direct};
use crate::awdl::MacAddr;
use crate::proto::mdns::{BrowseEvent, Found};
use crate::proto::sender::Receiver;

/// Peers asked at once.
const LIMIT: usize = 8;

/// A `/Discover` that ended, and what it was sent for.
pub(super) struct Probe {
    from: Source,
    address: SocketAddrV6,
    receiver: Option<Receiver>,
}

impl Probe {
    fn id(&self) -> String {
        match &self.from {
            Source::Service(found) => peer_id(found),
            Source::Radio(mac) => mac.to_string(),
        }
    }
}

enum Source {
    /// An mDNS instance.
    Service(Found),
    /// A peer in the radio's table.
    Radio(MacAddr),
}

pub(super) struct Probes {
    /// Where each service mDNS names is now, asked or still waiting.
    seen: HashMap<String, SocketAddrV6>,
    /// Services to ask once there is room, each at its newest address. The
    /// browser names only so many at once, and that bounds these too.
    waiting: VecDeque<(Found, SocketAddrV6)>,
    /// Only on a native link: no other has a table to ask, or prune, it by.
    direct: Option<Direct>,
    out: JoinSet<Probe>,
}

impl Probes {
    pub(super) fn new(native: bool) -> Self {
        Probes {
            seen: HashMap::new(),
            waiting: VecDeque::new(),
            direct: native.then(Direct::default),
            out: JoinSet::new(),
        }
    }

    /// How many more can be asked now.
    fn room(&self) -> usize {
        LIMIT.saturating_sub(self.out.len())
    }

    /// Takes in what mDNS says, whether or not there is room to ask.
    fn heard(&mut self, event: BrowseEvent, local: SocketAddrV6) {
        match event {
            BrowseEvent::Found(found) => self.found(found, local),
            BrowseEvent::Lost(instance) => self.lost(&instance),
        }
    }

    /// Queues the service mDNS found, unless it was already at that address.
    fn found(&mut self, found: Found, local: SocketAddrV6) {
        let Some(address) = endpoint(&found, local) else {
            // It isn't where it was any more, nor anywhere it can be asked.
            return self.lost(&found.instance);
        };
        if self.seen.get(&found.instance) == Some(&address) {
            return;
        }
        self.lost(&found.instance);
        self.seen.insert(found.instance.clone(), address);
        self.waiting.push_back((found, address));
    }

    fn lost(&mut self, instance: &str) {
        self.seen.remove(instance);
        self.waiting.retain(|(found, _)| found.instance != instance);
    }

    /// Asks the services waiting, as far as there is room.
    fn start<F>(&mut self, ask: impl Fn(SocketAddrV6) -> F)
    where
        F: Future<Output = Option<Receiver>> + Send + 'static,
    {
        while self.room() > 0
            && let Some((found, address)) = self.waiting.pop_front()
        {
            if let Some(direct) = &mut self.direct
                && let Some(mac) = MacAddr::from_link_local(found.addr)
            {
                direct.asking(mac);
            }
            // A probe to the same address may have failed while this waited.
            self.seen.insert(found.instance.clone(), address);
            self.ask(Source::Service(found), address, ask(address));
        }
    }

    /// The next probe to end, asking what mDNS names meanwhile, or nothing
    /// once the browser has stopped. Everything mDNS said goes first, also
    /// with no room: a probe's result may be for a service since withdrawn.
    pub(super) async fn next<F>(
        &mut self,
        events: &mut mpsc::Receiver<BrowseEvent>,
        local: SocketAddrV6,
        ask: impl Fn(SocketAddrV6) -> F,
    ) -> Option<Probe>
    where
        F: Future<Output = Option<Receiver>> + Send + 'static,
    {
        loop {
            self.start(&ask);
            tokio::select! {
                biased;
                event = events.recv() => self.heard(event?, local),
                Some(probe) = self.ended() => return Some(probe),
            }
        }
    }

    /// The line listing the receiver a probe found, if it found one. Looking
    /// up its signal takes a moment, so what mDNS said by then counts too.
    pub(super) async fn line(
        &mut self,
        probe: &Probe,
        events: &mut mpsc::Receiver<BrowseEvent>,
        local: SocketAddrV6,
        rssi: impl AsyncFnOnce(String) -> Option<i16>,
    ) -> Option<Value> {
        let rssi = match &probe.receiver {
            Some(_) => rssi(probe.id()).await,
            None => None,
        };
        while let Ok(event) = events.try_recv() {
            self.heard(event, local);
        }
        self.settle(probe).map(|peer| peer.line(rssi))
    }

    /// Asks the peers `near` that mDNS hasn't named, as far as there is room
    /// after the services waiting.
    pub(super) fn near<F>(
        &mut self,
        near: &[MacAddr],
        local: SocketAddrV6,
        ask: impl Fn(SocketAddrV6) -> F,
    ) where
        F: Future<Output = Option<Receiver>> + Send + 'static,
    {
        let room = if self.waiting.is_empty() {
            self.room()
        } else {
            0
        };
        let Some(direct) = &mut self.direct else {
            return;
        };
        let mut near = near.to_vec();
        near.retain(|mac| direct::target(local, *mac).is_some());
        for mac in direct.due(&near, Instant::now(), room) {
            if let Some(address) = direct::target(local, mac) {
                self.ask(Source::Radio(mac), address, ask(address));
            }
        }
    }

    fn ask(
        &mut self,
        from: Source,
        address: SocketAddrV6,
        answer: impl Future<Output = Option<Receiver>> + Send + 'static,
    ) {
        self.out.spawn(async move {
            let receiver = answer.await;
            Probe {
                from,
                address,
                receiver,
            }
        });
    }

    /// The next probe to end, or nothing when none is out.
    async fn ended(&mut self) -> Option<Probe> {
        loop {
            if let Ok(probe) = self.out.join_next().await? {
                return Some(probe);
            }
        }
    }

    /// Notes how a probe went, and gives the receiver to list if it found one.
    fn settle<'a>(&mut self, probe: &'a Probe) -> Option<Peer<'a>> {
        let (mac, service) = match &probe.from {
            Source::Service(found) => (
                MacAddr::from_link_local(found.addr),
                Some(found.instance.as_str()),
            ),
            Source::Radio(mac) => (Some(*mac), None),
        };
        // An advertisement withdrawn meanwhile lists nobody.
        let current = service.is_none_or(|name| self.seen.get(name) == Some(&probe.address));
        let receiver = probe.receiver.as_ref().filter(|_| current);
        if let Some(direct) = &mut self.direct
            && let Some(mac) = mac
        {
            match receiver {
                Some(_) => direct.listed(mac),
                None => direct.unanswered(mac, Instant::now()),
            }
        }
        if let Some(name) = service
            && current
            && receiver.is_none()
        {
            self.seen.remove(name);
        }
        Some(Peer {
            id: probe.id(),
            service,
            address: probe.address,
            receiver: receiver?,
        })
    }
}

#[cfg(test)]
#[path = "probes_tests.rs"]
mod tests;
