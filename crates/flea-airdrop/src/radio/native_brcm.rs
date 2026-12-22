//! Native AWDL takes priority over the injection backend.

use std::fs;
use std::net::Ipv6Addr;
use std::path::Path;
use std::time::Duration;

use tokio::sync::watch;

use super::brcm::{self, iovar, wire};
use super::injection::{Injection, AWDL_IFACE};
use super::journal::{Journal, Step};
use super::netlink::refused;
use super::rundir::RunDir;
use super::sys::System;
use super::types::{Backend, Capabilities, Error, Link, LinkState, MacAddr, Missing, Status};
use crate::proto::mdns::Record;

mod entry;
mod ledger;
mod peers;
mod poller;
use peers::Peers;
use poller::Poller;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLink {
    pub index: u32,
    pub mac: MacAddr,
    pub address: Ipv6Addr,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NativeStatus {
    Absent,
    Disabled,
    Waiting,
    Ready(NativeLink),
}

pub fn probe(root: &Path) -> NativeStatus {
    let brcm = root.join("sys/module/brcmfmac/parameters");
    if fs::read_to_string(brcm.join("awdl")).is_ok_and(|value| value.trim() == "0") {
        return NativeStatus::Disabled;
    }
    let iface = root.join("sys/class/net/awdl0");
    if iface.join("tun_flags").exists() {
        return NativeStatus::Absent;
    }
    if !iface.exists() {
        return if brcm.join("awdl").exists() || brcm.join("awdl_create_flags").exists() {
            NativeStatus::Waiting
        } else {
            NativeStatus::Absent
        };
    }
    let read = |name| fs::read_to_string(iface.join(name)).ok();
    let up = brcm::flags(root).is_some_and(|flags| flags & libc::IFF_UP as u32 != 0);
    let index = read("ifindex").and_then(|value| value.trim().parse().ok());
    let mac = read("address").and_then(|value| value.trim().parse().ok());
    let inet6 = fs::read_to_string(root.join("proc/net/if_inet6")).unwrap_or_default();
    let address = super::sys::parse_if_inet6(&inet6, AWDL_IFACE);
    match (up, index, mac, address) {
        (true, Some(index), Some(mac), Some((address, false)))
            if address.is_unicast_link_local() =>
        {
            NativeStatus::Ready(NativeLink {
                index,
                mac,
                address,
            })
        }
        _ => NativeStatus::Waiting,
    }
}

pub fn local() -> Option<NativeLink> {
    match probe(Path::new("/")) {
        NativeStatus::Ready(link) => Some(link),
        _ => None,
    }
}

pub fn capabilities(run: RunDir) -> Capabilities {
    let status = probe(Path::new("/"));
    if status == NativeStatus::Absent {
        return super::probe::from_config(run);
    }
    let mut caps = Capabilities::none();
    caps.backend = "native";
    caps.driver = Some("brcmfmac".into());
    caps.hardware = true;
    if status == NativeStatus::Disabled {
        caps.disabled = true;
        caps.missing.push(Missing {
            id: "radio",
            say: "The kernel AWDL switch is disabled.".into(),
        });
    } else {
        caps.status = Some(Status::Tested);
    }
    caps
}

pub struct Unified {
    injection: Injection,
    run: RunDir,
    journal: Option<Journal>,
    native: Option<tokio::task::JoinHandle<()>>,
    peers: Option<Poller>,
}

impl Unified {
    pub fn new(run: RunDir) -> Result<Self, String> {
        Ok(Self {
            injection: Injection::from_config(run.clone())?,
            run,
            journal: None,
            native: None,
            peers: None,
        })
    }
}

impl Backend for Unified {
    async fn up(&mut self) -> Result<Link, Error> {
        let link = match probe(Path::new("/")) {
            NativeStatus::Ready(link) if !left_on(&self.run, link.index) => link,
            NativeStatus::Absent => return self.injection.up().await,
            NativeStatus::Disabled => {
                return Err(Error::not_now("The kernel AWDL switch is disabled."))
            }
            NativeStatus::Waiting | NativeStatus::Ready(_) => {
                let dir = self.run.clone();
                let task = tokio::task::spawn_blocking(move || activate(dir));
                let (link, journal) = task
                    .await
                    .map_err(|error| Error::not_now(error.to_string()))??;
                self.journal = Some(journal);
                link
            }
        };
        let (state, rx) = watch::channel(LinkState::Up);
        let (peers, peer_rx) = watch::channel(Vec::new());
        let index = link.index;
        // Peers on AWDL that was running already belong to whoever runs it.
        let activated = self
            .journal
            .as_ref()
            .is_some_and(|journal| started_awdl(journal.steps(), index));
        let run = self.run.clone();
        let open = move || Peers::open(&run, index, link.mac, activated);
        self.peers = Some(Poller::start(open, peers));
        self.native = Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if local().is_none_or(|current| current.index != index) {
                    let _ = state.send(LinkState::Lost("Native AWDL went away.".into()));
                    break;
                }
            }
        }));
        Ok(Link {
            backend: "native",
            name: AWDL_IFACE.into(),
            index,
            mac: link.mac,
            addr: link.address,
            announce: None,
            peers: peer_rx,
            state: rx,
        })
    }

    async fn down(&mut self) -> Result<(), Error> {
        if let Some(task) = self.native.take() {
            task.abort();
            let _ = task.await;
            // The peers go first: undoing the journal can take the interface.
            if let Some(peers) = self.peers.take() {
                peers.stop().await;
            }
            if let Some(mut journal) = self.journal.take() {
                tokio::task::spawn_blocking(move || journal.undo(&System))
                    .await
                    .map_err(|error| Error::no_radio(error.to_string()))?
                    .map_err(Error::no_radio)?;
            }
            return Ok(());
        }
        self.injection.down().await
    }

    async fn recover(&mut self) -> Result<(), Error> {
        // The peers go first here too, and never stop Wi-Fi coming back.
        let run = self.run.clone();
        let reclaim = move || {
            // Until the journal is undone, a radio in it is nobody else's.
            let index = brcm::native_index();
            let activated = index.is_some_and(|index| started_awdl(&Journal::left(&run), index));
            ledger::reclaim(&run, index, activated, iovar::Kernel::open)
        };
        let reclaimed = tokio::task::spawn_blocking(reclaim).await;
        if let Err(error) = reclaimed.unwrap_or_else(|error| Err(error.into())) {
            tracing::warn!("the last session's AWDL peers: {error}");
        }
        self.injection.recover().await
    }

    fn advertise(&mut self, records: &[Record]) {
        if let Some(peers) = &self.peers {
            peers.advertise(wire::service_tlvs(records));
        }
    }
}

/// Whether these steps made the interface with this index, or turned AWDL on
/// there. A radio that has come in its place since is somebody else's.
fn started_awdl(steps: &[Step], index: u32) -> bool {
    steps.iter().any(|step| match step {
        Step::NativeInterface { index: made, .. } => *made == Some(index),
        Step::NativeAwdl { index: on } => *on == index,
        _ => false,
    })
}

/// Whether AWDL is on there because an ended session couldn't turn it off. One
/// that hasn't ended holds the journal, and shares the radio.
pub(super) fn left_on(run: &RunDir, index: u32) -> bool {
    Journal::open(run).is_ok_and(|journal| started_awdl(journal.steps(), index))
}

fn activate(run: RunDir) -> Result<(NativeLink, Journal), Error> {
    let mut journal = Journal::open(&run).map_err(|error| Error::no_radio(error.to_string()))?;
    journal.undo(&System).map_err(Error::no_radio)?;
    match bring_up(&mut journal) {
        Ok(link) => Ok((link, journal)),
        Err(error) => {
            journal.undo(&System).map_err(Error::no_radio)?;
            Err(Error::not_now(error.to_string()))
        }
    }
}

fn bring_up(journal: &mut Journal) -> std::io::Result<NativeLink> {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let index = if let Some(index) = brcm::native_index() {
        index
    } else {
        let station = brcm::station()?;
        let made = |index| Step::NativeInterface {
            station: station.clone(),
            index,
        };
        journal.record(made(None))?;
        brcm::interface(&station, false)?;
        let index = wait_until(deadline, brcm::native_index)?;
        journal.amend_last(made(Some(index)))?;
        index
    };
    let flags = brcm::flags(Path::new("/"))
        .ok_or_else(|| std::io::Error::other("Native AWDL disappeared."))?;
    journal.record(Step::NativeFlags { index, flags })?;
    brcm::set_flags(index, brcm::FLAGS)?;
    match iovar::Kernel::open(index) {
        Ok(mut firmware) => start_awdl(&mut firmware, journal, index)?,
        Err(error) => tracing::warn!("the native AWDL firmware: {error}"),
    }
    wait_until(deadline, local)
}

/// Turns AWDL on where it's known to be off, and keeps it in the journal
/// unless it's known to have been refused. On an interface that was there
/// already, firmware that won't say may be running for somebody else, so it's
/// left alone.
fn start_awdl(
    firmware: &mut impl iovar::Firmware,
    journal: &mut Journal,
    index: u32,
) -> std::io::Result<()> {
    match iovar::running(firmware) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!("whether native AWDL is on: {error}");
            if !started_awdl(journal.steps(), index) {
                return Ok(());
            }
        }
    }
    // Recorded first, so a crash leaves the firmware for the next start to stop.
    journal.record(Step::NativeAwdl { index })?;
    if let Err(error) = iovar::enable(firmware) {
        tracing::warn!("turning native AWDL on: {error}");
        if refused(&error) {
            journal.discard_last()?;
        }
    }
    Ok(())
}

fn wait_until<T>(
    deadline: std::time::Instant,
    mut read: impl FnMut() -> Option<T>,
) -> std::io::Result<T> {
    loop {
        if let Some(result) = read() {
            return Ok(result);
        }
        if std::time::Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Native AWDL did not become ready.",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests;
