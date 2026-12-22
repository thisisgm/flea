use std::io;
use std::net::SocketAddrV6;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;
use tokio::time::{timeout, Instant};

use crate::identity::AppleIdentity;
use crate::net::bluez::{BluezAdvertiser, Registration};
use crate::net::sender::{Event, Payload, Sender};
use crate::proto::ble::Advert;
use crate::proto::mdns::service_id;
use crate::proto::sender::{self, Outcome};

use super::config::{config_dir, Config};
use super::json::emit;
use super::radio::Lease;
use super::{stopped, Failure};

mod browse;
mod direct;
mod find;
mod probes;
use browse::browse_on;
use find::find;

pub fn random_id() -> io::Result<String> {
    let mut random = [0; 6];
    getrandom::fill(&mut random).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(service_id(random))
}

async fn advert(sender_record: Option<&[u8]>) -> Option<Registration> {
    let result = timeout(Duration::from_secs(3), async {
        let mut tag = [0; 3];
        getrandom::fill(&mut tag).map_err(|error| io::Error::other(error.to_string()))?;
        let mut advert = Advert::anonymous(tag);
        if let Some(raw) = sender_record
            && let Ok(record) = crate::identity::apple::verify(raw).await
        {
            for (slot, hash) in advert.hashes.iter_mut().zip(record.hashes) {
                if let (Ok(first), Ok(second)) = (
                    u8::from_str_radix(&hash[..2], 16),
                    u8::from_str_radix(&hash[2..4], 16),
                ) {
                    *slot = [first, second];
                }
            }
        }
        BluezAdvertiser::new().await?.advertise(advert).await
    })
    .await;
    match result {
        Ok(Ok(value)) => Some(value),
        Ok(Err(error)) => {
            eprintln!("flea-airdrop: Bluetooth wake unavailable: {error}");
            None
        }
        Err(_) => {
            eprintln!("flea-airdrop: Bluetooth wake timed out");
            None
        }
    }
}

pub async fn browse(seconds: u32, config: Config) -> Result<(), Failure> {
    let (sender, record) = sender_for(config)?;
    let lease = tokio::select! {
        result = Lease::acquire(seconds.saturating_add(5), true) => result?,
        _ = stopped() => return Ok(()),
    };
    let advert = tokio::select! {
        value = advert(record.as_deref()) => value,
        _ = stopped() => None,
    };
    let result = tokio::select! {
        result = browse_on(&lease, seconds, sender) => result,
        _ = stopped() => Ok(()),
        reason = lease.ended() => Err(Failure::radio(reason)),
    };
    if let Some(advert) = advert {
        advert.withdraw().await;
    }
    let release = lease.release().await;
    result.and(release)
}

pub async fn send(to: String, paths: Vec<PathBuf>, config: Config) -> Result<(), Failure> {
    let (sender, record) = sender_for(config)?;
    let lease = tokio::select! {
        result = Lease::acquire(3600, true) => result?,
        _ = stopped() => return Err(Failure::new(1, "cancelled", "The transfer was cancelled.")),
    };
    let advert = tokio::select! {
        value = advert(record.as_deref()) => value,
        _ = stopped() => None,
    };
    let result = tokio::select! {
        result = send_on(&lease, to, paths, sender) => result,
        _ = stopped() => Err(Failure::new(1, "cancelled", "The transfer was cancelled.")),
        reason = lease.ended() => Err(Failure::radio(reason)),
    };
    if let Some(advert) = advert {
        advert.withdraw().await;
    }
    let release = lease.release().await;
    send_result(result, release, io::stderr().lock())
}

fn send_result(
    result: Result<(), Failure>,
    release: Result<(), Failure>,
    mut warnings: impl io::Write,
) -> Result<(), Failure> {
    if let Err(error) = release {
        let _ = writeln!(
            warnings,
            "flea-airdrop: radio teardown warning: {}",
            error.reason
        );
    }
    result
}

async fn send_on(
    lease: &Lease,
    to: String,
    paths: Vec<PathBuf>,
    sender: Sender,
) -> Result<(), Failure> {
    let (address, flags) = find(lease, &to).await?;
    send_to(address, flags, to, paths, sender, emit).await
}

async fn send_to(
    address: SocketAddrV6,
    flags: u32,
    to: String,
    paths: Vec<PathBuf>,
    sender: Sender,
    mut emit: impl FnMut(serde_json::Value) -> io::Result<()>,
) -> Result<(), Failure> {
    if sender.discover(address).await?.is_none() {
        return Err(Failure::new(
            1,
            "no_peer",
            "The recipient is not accepting AirDrop.",
        ));
    }
    let count = paths.len();
    let payload = Payload::Files(paths);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send = sender.send(address, &payload, flags, Some(tx));
    tokio::pin!(send);
    let mut bytes = 0;
    let mut last = Instant::now();
    let outcome = loop {
        tokio::select! {
            event = rx.recv(), if !rx.is_closed() => {
                if let Some(Event::Progress(progress)) = event {
                    bytes = progress.sent;
                    if last.elapsed() >= Duration::from_millis(100) || progress.sent == progress.total {
                        emit(json!({"event":"progress","to":to,"bytes":progress.sent,"total_bytes":progress.total}))?;
                        last = Instant::now();
                    }
                }
            },
            result = &mut send => {
                while let Ok(event) = rx.try_recv() {
                    if let Event::Progress(progress) = event {
                        bytes = progress.sent;
                    }
                }
                break result?;
            },
        }
    };
    match outcome {
        Outcome::Delivered => emit(json!({"event":"sent","to":to,"files":count,"bytes":bytes}))?,
        Outcome::Declined => {
            return Err(Failure::new(
                1,
                "declined",
                "The recipient declined the transfer.",
            ))
        }
        Outcome::Failed(reason) => return Err(Failure::new(1, "failed", reason)),
    }
    Ok(())
}

fn sender_for(config: Config) -> io::Result<(Sender, Option<Vec<u8>>)> {
    let mut settings = sender::Config::new(config.name, random_id()?);
    match AppleIdentity::resolve(&config_dir()?.join("airdrop"))? {
        Some(identity) => {
            settings.sender_record = Some(identity.record.clone());
            let sender = Sender::with_client_identity(settings, Some(&identity.tls))?;
            Ok((sender, Some(identity.record)))
        }
        None => Ok((Sender::new(settings)?, None)),
    }
}

#[cfg(test)]
mod tests;
