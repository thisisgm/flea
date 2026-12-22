//! Finding the one receiver a send names, by its MAC or its service ID.

use std::io;
use std::net::SocketAddrV6;
use std::time::Duration;

use tokio::time::{sleep, timeout};

use super::browse::endpoint;
use super::{direct, Failure, Lease};
use crate::awdl::MacAddr;
use crate::net::mdns::Mdns;
use crate::proto::mdns::BrowseEvent;

const FIND: Duration = Duration::from_secs(20);
/// How long mDNS, which also says what the receiver supports, has before a
/// peer the radio hears is taken at its MAC's address.
const GRACE: Duration = Duration::from_secs(2);
const LOOK: Duration = Duration::from_millis(500);

/// The receiver's address and its TXT flags, 0 when they aren't known.
pub(super) async fn find(lease: &Lease, to: &str) -> Result<(SocketAddrV6, u32), Failure> {
    let local = lease.address()?;
    let wanted_mac = to.parse::<MacAddr>().ok();
    let (framed, mut relay) = lease.relay(None)?;
    let browse = async {
        let mut mdns = Mdns::on_interface(lease.link.index, &lease.link.interface)
            .with_framed(framed)
            .browse()
            .await?;
        while let Some(event) = mdns.events.recv().await {
            if let BrowseEvent::Found(found) = event
                && wanted_mac.map_or_else(
                    || found.instance.eq_ignore_ascii_case(to),
                    |mac| MacAddr::from_link_local(found.addr) == Some(mac),
                )
                && let Some(address) = endpoint(&found, local)
            {
                return Ok::<_, io::Error>(Some((address, found.flags)));
            }
        }
        Ok(None)
    };
    let target = wanted_mac.and_then(|mac| direct::target(local, mac));
    let heard = async {
        match wanted_mac.filter(|_| lease.native()) {
            Some(mac) => heard(mac, || lease.peers()).await,
            None => std::future::pending().await,
        }
    };
    let found = timeout(FIND, async {
        tokio::select! {
            found = browse => found,
            () = heard => Ok(target.map(|address| (address, 0))),
            () = relay.run() => Ok(None),
        }
    })
    .await;
    if let Ok(Ok(Some(peer))) = found {
        return Ok(peer);
    }
    // A discovered MAC remains reachable when its mDNS advertisement expires.
    if let Some(address) = target {
        return Ok((address, 0));
    }
    if let Ok(Err(error)) = found {
        return Err(error.into());
    }
    Err(Failure::new(1, "no_peer", "The recipient was not found."))
}

/// Waits, past mDNS's grace, until the radio hears `mac`: by then it's
/// registered with the firmware, so a connection can go out.
async fn heard<F>(mac: MacAddr, peers: impl Fn() -> F)
where
    F: Future<Output = Vec<(MacAddr, Option<i16>)>>,
{
    sleep(GRACE).await;
    while !peers().await.iter().any(|(peer, _)| *peer == mac) {
        sleep(LOOK).await;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tokio::time::Instant;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_peer_the_radio_hears_is_taken_once_mdns_had_its_chance() {
        let mac: MacAddr = "86:08:04:8a:2b:f4".parse().unwrap();
        let start = Instant::now();
        heard(mac, || async move { vec![(mac, Some(-50))] }).await;
        assert_eq!(start.elapsed(), GRACE);

        let looks = Cell::new(0);
        let start = Instant::now();
        heard(mac, || {
            looks.set(looks.get() + 1);
            let found = (looks.get() == 3).then_some((mac, None));
            async move { found.into_iter().collect() }
        })
        .await;
        assert_eq!(start.elapsed(), GRACE + 2 * LOOK);
    }
}
