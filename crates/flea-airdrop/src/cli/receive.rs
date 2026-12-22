use std::collections::HashMap;
use std::io;
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

use crate::identity::{apple, known_senders, AppleIdentity};
use crate::net::mdns::Mdns;
use crate::net::receiver::{Options, Receiver, ReceiverEvent, Request};
use crate::net::tls::Identity;
use crate::proto::mdns::{Burst, Service, RECEIVER_FLAGS};
use crate::proto::messages::Offer;
use crate::proto::receiver;

use super::args::Audience;
use super::config::{config_dir, data_dir, lock, runtime_dir, Config};
use super::json::{decisions, emit};
use super::radio::Lease;
use super::transfer::random_id;
use super::{stopped, Failure};

const CONTROL: &str = "flea-airdrop-receiver.sock";
const LOCK: &str = "flea-airdrop-receiver.lock";
const STATE: &str = "flea-airdrop-receiver.json";

pub fn active() -> Option<Config> {
    let dir = runtime_dir().ok()?;
    match lock(&dir.join(LOCK), libc::LOCK_NB) {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
        _ => return None,
    }
    let state = std::fs::read(dir.join(STATE)).ok()?;
    let state: serde_json::Value = serde_json::from_slice(&state).ok()?;
    Some(Config {
        dir: state["dir"].as_str()?.into(),
        dir_configured: true,
        name: state["name"].as_str()?.into(),
        audience: Audience::parse(state["audience"].as_str()?).ok()?,
    })
}

struct State(std::path::PathBuf);
impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn run(config: Config, auto: bool) -> Result<(), Failure> {
    let dir = runtime_dir()?;
    let _lock = lock(&dir.join(LOCK), libc::LOCK_NB)?;
    let socket = State(dir.join(CONTROL));
    match std::fs::remove_file(&socket.0) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let control = UnixListener::bind(&socket.0)?;
    let state = State(dir.join(STATE));
    let (identity, options) = setup(&config).await?;
    let lease = tokio::select! {
        result = Lease::acquire(3600, true) => result?,
        _ = stopped() => return Ok(()),
    };
    let result = serve(&lease, &state, &control, config, auto, identity, options).await;
    let release = lease.release().await;
    if let Some(mut client) = result? {
        let report = match &release {
            Ok(()) => json!({"state":"stopped"}),
            Err(error) => json!({"state":"failed","reason":error.reason}),
        };
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            client.write_all(report.to_string().as_bytes()),
        )
        .await;
    }
    release
}

pub async fn stop() -> Result<(), Failure> {
    stop_at(&runtime_dir()?, Duration::from_secs(35)).await?;
    emit(json!({"event":"receiver_state","state":"stopped"}))?;
    Ok(())
}

async fn stop_at(dir: &std::path::Path, within: Duration) -> Result<(), Failure> {
    let path = dir.join(CONTROL);
    let lock_path = dir.join(LOCK);
    tokio::time::timeout(within, async {
        let mut reply = None;
        loop {
            match lock(&lock_path, libc::LOCK_NB) {
                Ok(_) => return reply.unwrap_or(Ok(())),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
            if reply.is_none() {
                match UnixStream::connect(&path).await {
                    Ok(client) => reply = Some(stop_reply(client).await),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .map_err(|_| Failure::new(3, "timeout", "The AirDrop receiver did not stop."))?
}

async fn stop_reply(client: UnixStream) -> Result<(), Failure> {
    let mut bytes = Vec::new();
    if let Err(error) = client.take(4096).read_to_end(&mut bytes).await
        && error.kind() != io::ErrorKind::ConnectionReset
    {
        return Err(error.into());
    }
    // A peer that left without a report still has to release the receiver lock.
    if bytes.is_empty() {
        return Ok(());
    }
    let reply: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| Failure::radio("The receiver did not confirm Wi-Fi restoration."))?;
    if reply["state"] == "stopped" {
        return Ok(());
    }
    Err(Failure::radio(reply["reason"].as_str().unwrap_or(
        "The receiver did not confirm Wi-Fi restoration.",
    )))
}

pub fn status() -> serde_json::Value {
    let configured_dir = Config::load()
        .ok()
        .filter(|config| config.dir_configured)
        .map(|config| config.dir);
    match active() {
        Some(config) => json!({
            "event":"status", "receiving":true, "audience":config.audience, "dir":config.dir,
            "configured_dir":configured_dir,
        }),
        None => json!({"event":"status","receiving":false,"configured_dir":configured_dir}),
    }
}

async fn setup(config: &Config) -> Result<(Identity, Options), Failure> {
    let mut options = Options::new(receiver::Config::new(&config.name), config.dir.clone());
    let data = data_dir()?;
    let identity = if config.audience == Audience::Contacts {
        let config_path = config_dir()?.join("airdrop");
        if !apple::available().await {
            return Err(Failure::new(
                1,
                "contacts_rejected",
                "Apple record verification requires OpenSSL.",
            ));
        }
        let identity = AppleIdentity::resolve(&config_path)?.ok_or_else(|| {
            Failure::new(
                1,
                "contacts_rejected",
                "Contacts Only requires an Apple identity.",
            )
        })?;
        let record = apple::verify(&identity.record)
            .await
            .map_err(|error| Failure::new(1, "contacts_rejected", error))?;
        if apple::account(identity.tls.cert.as_ref()) != Some(&record.account) {
            return Err(Failure::new(
                1,
                "contacts_rejected",
                "The Apple certificate and record belong to different accounts.",
            ));
        }
        options.config.contacts_only = true;
        options.config.receiver_record = Some(identity.record);
        options.known_senders = known_senders(&config_path.join("known-senders"))?;
        identity.tls
    } else {
        Identity::load_or_generate(&data)?
    };
    Ok((identity, options))
}

async fn serve(
    lease: &Lease,
    state: &State,
    control: &UnixListener,
    config: Config,
    auto: bool,
    identity: Identity,
    options: Options,
) -> Result<Option<UnixStream>, Failure> {
    use std::io::Write;

    let address = lease.address()?;
    let (receiver, mut events) = Receiver::bind(address, &identity, options).await?;
    let id = random_id()?;
    let service = Service {
        host: format!("flea-{id}"),
        instance: id,
        port: address.port(),
        addr: *address.ip(),
        flags: RECEIVER_FLAGS,
    };
    let burst = lease.link.announce.map(|value| Burst {
        count: value.count,
        interval: value.interval,
        pause: value.pause,
    });
    let (framed, mut relay) = lease.relay(Some(service.announcement()))?;
    let advertisement = Mdns::on_interface(lease.link.index, &lease.link.interface)
        .with_burst(burst)
        .with_framed(framed)
        .register(service)
        .await?;
    let mut temporary = tempfile::NamedTempFile::new_in(
        state
            .0
            .parent()
            .ok_or_else(|| io::Error::other("Invalid receiver state path."))?,
    )?;
    temporary.write_all(
        &serde_json::to_vec(&json!({
            "audience":config.audience, "name":config.name, "dir":config.dir
        }))
        .map_err(io::Error::other)?,
    )?;
    temporary.persist(&state.0).map_err(io::Error::other)?;
    let mut receiver = tokio::spawn(receiver.run());
    let result = tokio::select! {
        _ = stopped() => Ok(None),
        incoming = control.accept() => incoming.map(|(client, _)| Some(client)).map_err(Failure::from),
        reason = lease.ended() => Err(Failure::radio(reason)),
        () = relay.run() => Ok(None),
        result = &mut receiver => result.map(|()| None).map_err(io::Error::other).map_err(Failure::from),
        result = process(&mut events, auto) => result.map(|()| None),
    };
    receiver.abort();
    relay.finish(advertisement.withdraw()).await;
    result
}

async fn process(
    events: &mut tokio::sync::mpsc::Receiver<ReceiverEvent>,
    auto: bool,
) -> Result<(), Failure> {
    let mut answers = (!auto).then(decisions);
    let mut pending = HashMap::<u64, Request>::new();
    loop {
        tokio::select! {
            decision = async {
                match &mut answers {
                    Some(answers) => answers.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                let Some(decision) = decision else { return Ok(()); };
                if let Some(request) = pending.remove(&decision.id) {
                    if decision.accept {
                        request.accept();
                    } else {
                        request.decline();
                    }
                }
            },
            event = events.recv() => match event {
                Some(ReceiverEvent::Request(request)) => {
                    let (items, total) = match &request.ask.offer {
                        Offer::Files(files) => (
                            files.iter().map(|file| file.name.clone()).collect(),
                            files.iter().try_fold(0u64, |total, file| total.checked_add(file.size?)),
                        ),
                        Offer::Urls(urls) => (urls.clone(), None),
                    };
                    emit(json!({
                        "event":"request", "id":request.id, "sender":request.ask.sender_computer_name,
                        "model":request.ask.sender_model_name, "items":items, "total_bytes":total,
                        "timeout":receiver::ASK_TIMEOUT.as_secs(), "contact_verified":request.contact_verified,
                    }))?;
                    if auto {
                        request.accept();
                    } else {
                        pending.retain(|_, request| !request.is_closed());
                        pending.insert(request.id, request);
                    }
                }
                Some(ReceiverEvent::Withdrawn { id }) => {
                    pending.remove(&id);
                    emit(json!({"event":"withdrawn","id":id}))?;
                }
                Some(ReceiverEvent::Progress { id, bytes, total_bytes, file }) => {
                    emit(json!({"event":"progress","id":id,"bytes":bytes,"total_bytes":total_bytes,"file":file}))?;
                }
                Some(ReceiverEvent::Received { id, paths }) => {
                    emit(json!({"event":"received","id":id,"paths":paths}))?;
                }
                Some(ReceiverEvent::Urls { id, urls }) => emit(json!({"event":"urls","id":id,"urls":urls}))?,
                Some(ReceiverEvent::Failed { id, reason }) => {
                    emit(json!({"event":"failed","id":id,"code":"failed","reason":reason}))?;
                }
                Some(ReceiverEvent::Discovered { .. }) => {}
                None => return Ok(()),
            },
        }
    }
}
