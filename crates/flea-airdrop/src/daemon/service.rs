//! The service: one task owns the radio backend and its leases, and the
//! D-Bus object hands it the calls. Everything that ends a lease (release,
//! expiry, the owner leaving the bus, the link going) goes through that
//! task, so they can't race.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::radio::types::{Backend, Capabilities, ErrorKind, Link, LinkState, PeerInfo};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use zbus::fdo::{DBusProxy, NameOwnerChangedStream};
use zbus::message::Header;
use zbus::names::{BusName, OwnedUniqueName};
use zbus::object_server::{InterfaceRef, SignalEmitter};
use zbus::zvariant::{OwnedValue, Value};

use crate::daemon::api::{self, LinkInfo, ACQUIRE, NAME, PATH};

mod options;
pub use options::{ApiError, Options};

/// What the properties read, kept by the task.
#[derive(Debug, Clone)]
struct Shared {
    state: &'static str,
    lease: u64,
    holders: Vec<u64>,
    expires: Option<Instant>,
    link: Option<LinkInfo>,
    peers: Vec<PeerInfo>,
    /// The last lease to end, and why.
    last_end: (u64, String),
}

type Reply<T> = oneshot::Sender<Result<T, ApiError>>;

/// The probe, which runs apart from the backend.
type Prober = Arc<dyn Fn() -> Capabilities + Send + Sync>;

enum Cmd {
    Acquire {
        owner: OwnedUniqueName,
        duration: u32,
        /// The lease outlives its owner on the bus.
        mode: AcquireMode,
        reply: Reply<(u64, LinkInfo)>,
    },
    Release {
        owner: OwnedUniqueName,
        /// The caller may release a detached lease.
        root: bool,
        lease: u64,
        reply: Reply<()>,
    },
    Announce {
        owner: OwnedUniqueName,
        lease: u64,
        frame: Vec<u8>,
        reply: Reply<()>,
    },
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AcquireMode {
    Exclusive,
    Shared,
    Detached,
}

/// The D-Bus object.
struct Radio {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    prober: Prober,
    polkit: bool,
}

#[zbus::interface(name = "com.thisisgm.flea.AirDrop.Radio1")]
impl Radio {
    async fn probe(&self) -> Result<String, ApiError> {
        let prober = self.prober.clone();
        let caps = tokio::task::spawn_blocking(move || prober())
            .await
            .map_err(|e| ApiError::NoRadio(e.to_string()))?;
        serde_json::to_string(&caps).map_err(|error| ApiError::NoRadio(error.to_string()))
    }

    async fn acquire(
        &self,
        duration: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(u64, HashMap<String, OwnedValue>), ApiError> {
        self.acquire_authorized(duration, AcquireMode::Exclusive, &header, conn)
            .await
    }

    async fn acquire_shared(
        &self,
        duration: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(u64, HashMap<String, OwnedValue>), ApiError> {
        self.acquire_authorized(duration, AcquireMode::Shared, &header, conn)
            .await
    }

    async fn acquire_detached(
        &self,
        duration: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(u64, HashMap<String, OwnedValue>), ApiError> {
        let owner = sender(&header)?;
        if !self.root(conn, &owner).await? {
            return Err(ApiError::NotAuthorized(
                "Only root may hold AirDrop's radio past its own exit.".into(),
            ));
        }
        self.acquire_as(owner, duration, AcquireMode::Detached)
            .await
    }

    async fn release(
        &self,
        lease: u64,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<(), ApiError> {
        let owner = sender(&header)?;
        let root = self.root(conn, &owner).await?;
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Release {
            owner,
            root,
            lease,
            reply,
        })
        .await?;
        rx.await.map_err(gone)?
    }

    async fn announce_frame(
        &self,
        lease: u64,
        frame: Vec<u8>,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), ApiError> {
        if frame.len() > crate::radio::announce::MAX_FRAME {
            return Err(ApiError::NoRadio(
                "Announcement exceeds the frame limit.".into(),
            ));
        }
        let owner = sender(&header)?;
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Announce {
            owner,
            lease,
            frame,
            reply,
        })
        .await?;
        rx.await.map_err(gone)?
    }

    #[zbus(property)]
    async fn expires_in(&self) -> u32 {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .expires
            .map_or(0, |at| {
                u32::try_from(at.saturating_duration_since(Instant::now()).as_secs())
                    .unwrap_or(u32::MAX)
            })
    }

    #[zbus(signal, name = "StateChanged")]
    async fn radio_state(
        emitter: &SignalEmitter<'_>,
        lease: u64,
        state: &str,
        reason: &str,
    ) -> zbus::Result<()>;

    async fn lease_active(&self, lease: u64) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .holders
            .contains(&lease)
    }

    #[zbus(signal)]
    async fn lease_ended(emitter: &SignalEmitter<'_>, lease: u64, reason: &str)
        -> zbus::Result<()>;

    #[zbus(property, name = "State")]
    async fn current_state(&self) -> String {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .state
            .to_string()
    }

    #[zbus(property)]
    async fn lease(&self) -> u64 {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lease
    }

    #[zbus(property)]
    async fn link(&self) -> HashMap<String, OwnedValue> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .link
            .as_ref()
            .map(LinkInfo::to_dict)
            .unwrap_or_default()
    }

    #[zbus(property)]
    async fn last_end(&self) -> (u64, String) {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_end
            .clone()
    }

    #[zbus(property)]
    async fn peers(&self) -> Vec<HashMap<String, OwnedValue>> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .peers
            .iter()
            .map(|p| {
                let mut d = HashMap::new();
                d.insert("mac".to_string(), owned(Value::from(p.mac.to_string())));
                if let Some(rssi) = p.rssi {
                    d.insert("rssi".to_string(), owned(Value::from(i16::from(rssi))));
                }
                d
            })
            .collect()
    }
}

impl Radio {
    async fn acquire_authorized(
        &self,
        duration: u32,
        mode: AcquireMode,
        header: &Header<'_>,
        conn: &zbus::Connection,
    ) -> Result<(u64, HashMap<String, OwnedValue>), ApiError> {
        let owner = sender(header)?;
        if self.polkit && !authorized(conn, &owner).await? {
            return Err(ApiError::NotAuthorized(
                "Not allowed to turn on AirDrop's radio from this session: polkit allows it from a local session, and asks others, such as over SSH, for an administrator's password (action com.thisisgm.flea.airdrop.acquire).".into(),
            ));
        }
        self.acquire_as(owner, duration, mode).await
    }

    async fn acquire_as(
        &self,
        owner: OwnedUniqueName,
        duration: u32,
        mode: AcquireMode,
    ) -> Result<(u64, HashMap<String, OwnedValue>), ApiError> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Acquire {
            owner,
            duration: duration.clamp(1, 3600),
            mode,
            reply,
        })
        .await?;
        let (lease, link) = rx.await.map_err(gone)??;
        Ok((lease, link.to_dict()))
    }

    /// Whether the caller is root, or, with polkit off for a fake radio,
    /// trusted as if it were.
    async fn root(&self, conn: &zbus::Connection, who: &OwnedUniqueName) -> Result<bool, ApiError> {
        Ok(!self.polkit || is_root(conn, who).await?)
    }

    async fn send(&self, cmd: Cmd) -> Result<(), ApiError> {
        self.tx
            .send(cmd)
            .await
            .map_err(|_| ApiError::NoRadio("flea-airdropd is shutting down.".into()))
    }
}

fn owned(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().expect("no file descriptors")
}

fn gone(_: oneshot::error::RecvError) -> ApiError {
    ApiError::NoRadio("flea-airdropd is shutting down.".into())
}

fn sender(header: &Header<'_>) -> Result<OwnedUniqueName, ApiError> {
    header
        .sender()
        .map(|s| s.to_owned().into())
        .ok_or_else(|| ApiError::NotAuthorized("A caller with no bus name.".into()))
}

struct Holder {
    id: u64,
    owner: OwnedUniqueName,
    mode: AcquireMode,
    expires: Instant,
    owner_watch: Option<NameOwnerChangedStream>,
}

/// One physical radio session shared by independently expiring leases.
struct Live {
    holders: Vec<Holder>,
    link: Link,
    info: LinkInfo,
    last_announce: Option<Instant>,
    /// The lease whose receiver the radio carries service records for.
    advertiser: Option<u64>,
}

impl Live {
    /// Whether another lease can join the session. An exclusive one can when
    /// the kernel runs the radio, where receiving takes nothing from a browse
    /// or a send, and nobody else holds it that way.
    fn admits(&self, mode: AcquireMode) -> bool {
        const MAX_HOLDERS: usize = 64;
        let shared = |holder: &Holder| holder.mode == AcquireMode::Shared;
        self.holders.len() < MAX_HOLDERS
            && match mode {
                AcquireMode::Shared => true,
                AcquireMode::Exclusive => {
                    self.link.backend == "native" && self.holders.iter().all(shared)
                }
                AcquireMode::Detached => false,
            }
    }
}

/// The task that owns the backend.
struct Task<B> {
    backend: B,
    conn: zbus::Connection,
    iface: InterfaceRef<Radio>,
    shared: Arc<Mutex<Shared>>,
    next: u64,
    live: Option<Live>,
}

enum Event {
    Cmd(Option<Cmd>),
    Expired,
    OwnerGone(OwnedUniqueName),
    Peers,
    State,
}

/// Recovers what a previous flea-airdropd left, then serves `backend`, with `probe`
/// answering `Probe()`, until `shutdown` completes, when it takes the radio
/// down.
mod run;
pub use run::serve;

mod polkit;
use polkit::{authorized, is_root};
mod lease;
