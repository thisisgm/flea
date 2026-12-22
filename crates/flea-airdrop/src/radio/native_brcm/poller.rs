//! The task that keeps a native link's peers up to date, off the async threads.

use std::io;
use std::time::Duration;

use tokio::sync::{oneshot, watch};
use tokio::task::{spawn_blocking, JoinHandle};

use super::peers::Peers;
use crate::radio::brcm::iovar::Firmware;
use crate::radio::types::PeerInfo;

/// Between reads of the firmware's peer table.
const POLL: Duration = Duration::from_secs(2);

/// The task polling the peers. It ends, and cleans up, when it's stopped,
/// when this is dropped, or when nobody reads the peers any more.
pub(super) struct Poller {
    stop: oneshot::Sender<()>,
    service: watch::Sender<Vec<u8>>,
    task: JoinHandle<()>,
}

impl Poller {
    /// `open` runs on a blocking thread, as every firmware call does.
    pub(super) fn start<F: Firmware>(
        open: impl FnOnce() -> io::Result<Peers<F>> + Send + 'static,
        publish: watch::Sender<Vec<PeerInfo>>,
    ) -> Poller {
        let (stop, stopped) = oneshot::channel();
        let (service, tlvs) = watch::channel(Vec::new());
        let task = tokio::spawn(async move {
            let opened = spawn_blocking(open).await;
            match opened.unwrap_or_else(|error| Err(io::Error::other(error))) {
                Ok(peers) => run(peers, publish, tlvs, stopped).await,
                Err(error) => tracing::warn!("the native AWDL peers: {error}"),
            }
        });
        Poller {
            stop,
            service,
            task,
        }
    }

    /// See [`Peers::advertise`].
    pub(super) fn advertise(&self, tlvs: Vec<u8>) {
        self.service.send_if_modified(|current| {
            let changed = *current != tlvs;
            *current = tlvs;
            changed
        });
    }

    pub(super) async fn stop(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

async fn run<F: Firmware>(
    mut peers: Peers<F>,
    publish: watch::Sender<Vec<PeerInfo>>,
    mut service: watch::Receiver<Vec<u8>>,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut failing = false;
    loop {
        let tlvs = service.borrow_and_update().clone();
        let step = spawn_blocking(move || {
            peers.advertise(&tlvs);
            let near = peers.poll();
            (peers, near)
        });
        let near;
        (peers, near) = match step.await {
            Ok(step) => step,
            Err(error) => {
                tracing::warn!("the native AWDL peers: {error}");
                return;
            }
        };
        match near {
            Ok(near) => {
                failing = false;
                publish.send_if_modified(|current| {
                    let changed = *current != near;
                    *current = near;
                    changed
                });
            }
            Err(error) if !failing => {
                failing = true;
                tracing::warn!("reading the native AWDL peers: {error}");
            }
            Err(_) => {}
        }
        tokio::select! {
            _ = &mut stopped => break,
            () = publish.closed() => break,
            Ok(()) = service.changed() => {}
            () = tokio::time::sleep(POLL) => {}
        }
    }
    let _ = spawn_blocking(move || drop(peers)).await;
}

#[cfg(test)]
#[path = "poller_tests.rs"]
mod tests;
