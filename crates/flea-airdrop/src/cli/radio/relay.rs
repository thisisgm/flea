//! Multicast mDNS over native AWDL, where the firmware sends only frames in
//! Apple's SNAP framing. The daemon, which holds the privilege, sends them
//! one at a time, no closer together than it allows.

use std::future::Future;
use std::io;
use std::net::Ipv6Addr;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{interval, sleep, timeout, MissedTickBehavior};

use super::Lease;
use crate::awdl::MacAddr;
use crate::daemon::api;
use crate::net::mdns::Framed;
use crate::radio::announce;

/// A receiver's announcement repeats this often: a peer visits our channel
/// for only some of the time.
const ANNOUNCE: Duration = Duration::from_secs(3);
/// Just past the daemon's limit of one frame each 50 ms.
const SPACING: Duration = Duration::from_millis(55);
/// Tries for a frame while another program's frames hold the limit.
const TRIES: usize = 5;
/// Messages waiting to be sent. Later ones are dropped, and asked for again.
const QUEUE: usize = 16;
/// The longest a receiver's end waits for its goodbye to go out.
const END: Duration = Duration::from_secs(1);

/// Where an mDNS engine puts the messages it wants sent.
type Messages = mpsc::Sender<Framed>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Yes,
    /// Too soon after the last one.
    Busy,
    /// This frame can't go; another might.
    Refused,
    /// The lease or the daemon is gone.
    Ended,
}

pub trait Air {
    fn send(&self, frame: Vec<u8>) -> impl Future<Output = Sent>;
}

impl Air for &Lease {
    async fn send(&self, frame: Vec<u8>) -> Sent {
        let Some(proxy) = &self.proxy else {
            return Sent::Ended;
        };
        let call = proxy.announce_frame(self.id, frame);
        match timeout(Duration::from_secs(2), call).await {
            Ok(Ok(())) => Sent::Yes,
            Ok(Err(error)) => {
                tracing::debug!("native mDNS: {error}");
                match api::api_error(&error) {
                    Some(("NotNow", _)) => Sent::Busy,
                    Some(("NoRadio", _)) => Sent::Refused,
                    _ => Sent::Ended,
                }
            }
            Err(_) => Sent::Refused,
        }
    }
}

/// Sends an mDNS engine's messages over the native path. On another radio
/// it takes none and does nothing.
pub struct Relay<A> {
    air: Option<A>,
    mac: MacAddr,
    address: Ipv6Addr,
    messages: mpsc::Receiver<Framed>,
    announcement: Option<Vec<u8>>,
    sequence: u16,
}

impl Lease {
    /// A relay for this lease's link, and where an [`Mdns`] sends to it.
    /// `announcement` is repeated for as long as the relay runs.
    ///
    /// [`Mdns`]: crate::net::mdns::Mdns
    pub fn relay(
        &self,
        announcement: Option<Vec<u8>>,
    ) -> io::Result<(Option<Messages>, Relay<&Lease>)> {
        let mac = self.link.mac.parse().map_err(io::Error::other)?;
        let address = *self.address()?.ip();
        let air = (self.owned && self.native() && self.proxy.is_some()).then_some(self);
        Ok(Relay::new(air, mac, address, announcement))
    }
}

impl<A: Air> Relay<A> {
    fn new(
        air: Option<A>,
        mac: MacAddr,
        address: Ipv6Addr,
        announcement: Option<Vec<u8>>,
    ) -> (Option<Messages>, Self) {
        let (tx, messages) = mpsc::channel(QUEUE);
        let relay = Relay {
            mac,
            address,
            messages,
            announcement,
            sequence: 0,
            air,
        };
        (relay.air.is_some().then_some(tx), relay)
    }

    /// Runs until it's dropped. A lease that ends is somebody else's to
    /// notice, so this then only waits.
    pub async fn run(&mut self) {
        let mut announce = interval(ANNOUNCE);
        announce.set_missed_tick_behavior(MissedTickBehavior::Delay);
        while self.air.is_some() {
            let repeats = self.announcement.is_some();
            let message = tokio::select! {
                Some(Framed::Message(dns) | Framed::Goodbye(dns)) = self.messages.recv() => dns,
                _ = announce.tick(), if repeats => {
                    self.announcement.clone().unwrap_or_default()
                }
                else => break,
            };
            self.deliver(&message).await;
        }
        std::future::pending().await
    }

    /// Sends the goodbye that `withdraw` has the engine hand over, once
    /// [`run`](Relay::run) has stopped. Replies still queued would use up the
    /// time there is, so they make way for it.
    pub async fn finish(&mut self, withdraw: impl Future) {
        let goodbye = async {
            while let Some(message) = self.messages.recv().await {
                if let Framed::Goodbye(dns) = message {
                    return self.deliver(&dns).await;
                }
            }
        };
        let _ = timeout(END, async { tokio::join!(withdraw, goodbye) }).await;
    }

    async fn deliver(&mut self, dns: &[u8]) {
        self.sequence = self.sequence.wrapping_add(1);
        let frame = match announce::build(self.mac, self.address, self.sequence, dns) {
            Ok(frame) => frame,
            Err(error) => {
                tracing::debug!("native mDNS: {error}");
                return;
            }
        };
        for _ in 0..TRIES {
            let Some(air) = &self.air else { return };
            let sent = air.send(frame.clone()).await;
            if sent == Sent::Ended {
                self.air = None;
                return;
            }
            sleep(SPACING).await;
            if sent != Sent::Busy {
                return;
            }
        }
    }
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
