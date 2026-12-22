//! `flea-airdrop browse`: every receiver near, found by mDNS or by asking
//! the radio's own peers, as `peer` events.

use std::net::SocketAddrV6;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::{interval, timeout, MissedTickBehavior};

use super::probes::Probes;
use super::{emit, Failure, Lease, Sender};
use crate::awdl::MacAddr;
use crate::net::mdns::Mdns;
use crate::proto::mdns::Found;
use crate::proto::sender::Receiver;

/// Between looks at the radio's peers.
const LOOK: Duration = Duration::from_secs(2);
/// A peer that says nothing for this long isn't taking AirDrop now.
const ASK: Duration = Duration::from_secs(5);

pub(super) async fn browse_on(lease: &Lease, seconds: u32, sender: Sender) -> Result<(), Failure> {
    let sender = Arc::new(sender);
    let local = lease.address()?;
    let (framed, mut relay) = lease.relay(None)?;
    let mut mdns = Mdns::on_interface(lease.link.index, &lease.link.interface)
        .with_framed(framed)
        .browse()
        .await?;
    let ask = |address: SocketAddrV6| {
        let sender = sender.clone();
        async move { sender.discover(address).await.ok().flatten() }
    };
    let mut probes = Probes::new(lease.native());
    let mut look = interval(LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let relay = relay.run();
    let deadline = tokio::time::sleep(Duration::from_secs(seconds.into()));
    tokio::pin!(relay, deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => return Ok(()),
            () = &mut relay => {}
            _ = look.tick(), if lease.native() => {
                let near: Vec<_> = lease.peers().await.into_iter().map(|(mac, _)| mac).collect();
                probes.near(&near, local, |address| {
                    let answer = timeout(ASK, ask(address));
                    async move { answer.await.ok().flatten() }
                });
            }
            probe = probes.next(&mut mdns.events, local, ask) => {
                let Some(probe) = probe else {
                    return Err(Failure::radio("The mDNS browser stopped."));
                };
                let rssi = async |id: String| lease.rssi(&id).await;
                if let Some(line) = probes.line(&probe, &mut mdns.events, local, rssi).await {
                    emit(line)?;
                }
            }
        }
    }
}

/// A receiver to list.
pub(super) struct Peer<'a> {
    pub(super) id: String,
    pub(super) service: Option<&'a str>,
    pub(super) address: SocketAddrV6,
    pub(super) receiver: &'a Receiver,
}

impl Peer<'_> {
    pub(super) fn line(&self, rssi: Option<i16>) -> Value {
        let model = self.receiver.model_name.as_deref();
        json!({
            "event":"peer", "id":self.id, "rssi":rssi, "service_id":self.service,
            "name":self.receiver.computer_name, "model":model,
            "address":self.address.to_string(),
            "phone":model.is_some_and(|model| model.starts_with("iPhone")),
        })
    }
}

pub(super) fn peer_id(found: &Found) -> String {
    MacAddr::from_link_local(found.addr)
        .map_or_else(|| found.instance.clone(), |mac| mac.to_string())
}

pub(super) fn endpoint(found: &Found, local: SocketAddrV6) -> Option<SocketAddrV6> {
    (found.addr.is_unicast_link_local() && found.addr != *local.ip() && found.port != 0)
        .then(|| SocketAddrV6::new(found.addr, found.port, 0, local.scope_id()))
}
