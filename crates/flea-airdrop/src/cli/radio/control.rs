use std::path::PathBuf;

use tokio::net::{UnixListener, UnixStream};

use super::*;
use crate::cli::config::{lock, runtime_dir};
use crate::cli::json::emit;
use crate::cli::stopped;

struct Control(PathBuf);
impl Drop for Control {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn up(seconds: u32) -> Result<(), Failure> {
    let dir = runtime_dir()?;
    let _lock = lock(&dir.join("flea-airdrop-radio.lock"), libc::LOCK_NB)?;
    let path = dir.join("flea-airdrop-radio.sock");
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let listener = UnixListener::bind(&path)?;
    let _control = Control(path);
    let lease = tokio::select! {
        result = Lease::acquire(seconds, false) => result?,
        _ = stopped() => return Ok(()),
    };
    let mut client = None;
    let result = async {
        emit(json!({
            "event": "ready", "backend": lease.link.backend, "interface": lease.link.interface,
            "index": lease.link.index, "mac": lease.link.mac, "address": lease.link.address, "lease": lease.id,
        }))?;
        let reason = tokio::select! {
            _ = stopped() => "cancelled".into(),
            reason = lease.ended() => reason,
            _ = tokio::time::sleep(Duration::from_secs(seconds.into())) => "expired".into(),
            accepted = listener.accept() => {
                client = Some(accepted?.0);
                "released".into()
            },
        };
        Ok::<_, Failure>(reason)
    }.await;
    lease.release().await?;
    if let Some(client) = client {
        client.writable().await?;
        client.try_write(b"ok")?;
    }
    emit(json!({"event":"radio_state","state":"idle","reason":result?}))?;
    Ok(())
}

pub async fn down() -> Result<(), Failure> {
    use tokio::io::AsyncReadExt;

    let socket = match runtime_dir() {
        Ok(dir) => UnixStream::connect(dir.join("flea-airdrop-radio.sock")).await,
        Err(_) => Err(io::ErrorKind::NotFound.into()),
    };
    let reason = match socket {
        Ok(mut client) => {
            let mut response = [0; 2];
            tokio::time::timeout(Duration::from_secs(35), client.read_exact(&mut response))
                .await
                .map_err(Failure::radio)??;
            if &response != b"ok" {
                return Err(Failure::radio("The radio could not be released."));
            }
            "released"
        }
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            release_detached().await?
        }
        Err(error) => return Err(error.into()),
    };
    emit(json!({"event":"radio_state","state":"idle","reason":reason}))?;
    Ok(())
}

async fn release_detached() -> Result<&'static str, Failure> {
    // SAFETY: geteuid takes no arguments.
    if unsafe { libc::geteuid() } != 0 {
        return Ok("no-owned-lease");
    }
    let lookup = async {
        let proxy = connect().await?;
        let id = proxy.lease().await?;
        Ok::<_, zbus::Error>((proxy, id))
    };
    let Ok(Ok((proxy, id))) = tokio::time::timeout(Duration::from_secs(3), lookup).await else {
        return Ok("already-idle");
    };
    if id == 0 {
        return Ok("already-idle");
    }
    let result = tokio::time::timeout(Duration::from_secs(35), proxy.release(id))
        .await
        .map_err(Failure::radio)?;
    match result {
        Ok(()) => Ok("released"),
        Err(error) if api::api_error(&error).is_some_and(|(code, _)| code == "StaleLease") => {
            Ok("no-owned-lease")
        }
        Err(error) => Err(Failure::radio(error)),
    }
}
