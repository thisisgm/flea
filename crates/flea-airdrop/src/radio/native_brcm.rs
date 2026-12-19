//! Native AWDL takes priority over the injection backend.

use std::fs;
use std::net::Ipv6Addr;
use std::path::Path;
use std::time::Duration;

use tokio::sync::watch;

use super::brcm;
use super::injection::{Injection, AWDL_IFACE};
use super::journal::{Journal, Step};
use super::rundir::RunDir;
use super::sys::System;
use super::types::{Backend, Capabilities, Error, Link, LinkState, MacAddr, Missing, Status};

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
}

impl Unified {
    pub fn new(run: RunDir) -> Result<Self, String> {
        Ok(Self {
            injection: Injection::from_config(run.clone())?,
            run,
            journal: None,
            native: None,
        })
    }
}

impl Backend for Unified {
    async fn up(&mut self) -> Result<Link, Error> {
        let link = match probe(Path::new("/")) {
            NativeStatus::Ready(link) => link,
            NativeStatus::Absent => return self.injection.up().await,
            NativeStatus::Disabled => {
                return Err(Error::not_now("The kernel AWDL switch is disabled."))
            }
            NativeStatus::Waiting => {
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
        self.native = Some(tokio::spawn(async move {
            let _peers = peers;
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
        self.injection.recover().await
    }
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
    if brcm::native_index().is_none() {
        let station = brcm::station()?;
        journal.record(Step::NativeInterface {
            station: station.clone(),
        })?;
        brcm::interface(&station, false)?;
    }
    let index = wait_until(deadline, brcm::native_index)?;
    let flags = brcm::flags(Path::new("/"))
        .ok_or_else(|| std::io::Error::other("Native AWDL disappeared."))?;
    journal.record(Step::NativeFlags { index, flags })?;
    brcm::set_flags(index, brcm::FLAGS)?;
    wait_until(deadline, local)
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
mod tests {
    use super::*;

    #[tokio::test]
    async fn startup_recovery_releases_the_lock_for_native_activation() {
        let root = tempfile::tempdir().unwrap();
        let run = RunDir::new(root.path());
        let mut radio = Unified::new(run.clone()).unwrap();
        radio.recover().await.unwrap();
        let journal =
            Journal::open(&run).expect("native activation can lock the recovered journal");
        assert!(journal.is_empty());
    }
}
