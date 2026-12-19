//! The receiver driver: accepts TLS connections and runs a
//! [`proto::receiver::Connection`](crate::proto::receiver::Connection) on
//! each, asking the frontend about every `/Ask` and writing uploads through
//! [`Staging`].

use std::collections::HashMap;
use std::io;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio::time::{sleep_until, timeout, Instant};
use tokio_rustls::TlsAcceptor;

use super::staging::Staging;
use super::tls::{self, Identity};
use crate::proto::messages::{AskRequest, DiscoverRequest, Offer};
use crate::proto::receiver::{Answer, Config, Connection, Event};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Most connections from one address at a time.
const MAX_PER_PEER: usize = 4;
/// An upload must bring at least this much in every `RATE_WINDOW`, about
/// 1 KiB/s, or it's ended: a trickle would otherwise hold it open for good.
const MIN_UPLOAD_BYTES: u64 = 32 << 10;
const RATE_WINDOW: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Options {
    pub config: Config,
    /// Where received files go.
    pub destination: PathBuf,
    pub max_connections: usize,
    pub known_senders: std::collections::BTreeSet<String>,
    /// A connection with no traffic for this long, and no prompt up, is
    /// closed.
    pub idle_timeout: Duration,
}

impl Options {
    pub fn new(config: Config, destination: PathBuf) -> Self {
        Options {
            config,
            destination,
            max_connections: 16,
            known_senders: Default::default(),
            idle_timeout: Duration::from_secs(60),
        }
    }
}

/// An `/Ask` waiting for the user. Dropping it declines.
#[derive(Debug)]
pub struct Request {
    pub id: u64,
    pub peer: SocketAddrV6,
    pub ask: AskRequest,
    pub contact_verified: bool,
    reply: oneshot::Sender<Answer>,
}

impl Request {
    pub fn is_closed(&self) -> bool {
        self.reply.is_closed()
    }
    pub fn accept(self) {
        let _ = self.reply.send(Answer::Accept);
    }

    pub fn decline(self) {
        let _ = self.reply.send(Answer::Decline);
    }
}

/// What happened, for the frontend. `id` ties a transfer's events together.
#[derive(Debug)]
pub enum ReceiverEvent {
    Discovered {
        peer: SocketAddrV6,
        request: DiscoverRequest,
    },
    Request(Request),
    /// The sender left, or the prompt timed out, before an answer.
    Withdrawn {
        id: u64,
    },
    Urls {
        id: u64,
        urls: Vec<String>,
    },
    Progress {
        id: u64,
        bytes: u64,
        total_bytes: Option<u64>,
        file: String,
    },
    Received {
        id: u64,
        paths: Vec<PathBuf>,
    },
    Failed {
        id: u64,
        reason: String,
    },
}

pub struct Receiver {
    listener: TcpListener,
    acceptor: TlsAcceptor,
    options: Arc<Options>,
    config: Arc<Config>,
    events: mpsc::Sender<ReceiverEvent>,
    ids: Arc<AtomicU64>,
    slots: Arc<Mutex<Slots>>,
}

/// The connections being served. When every slot is taken, a new connection
/// takes the place of the one that has gone longest without finishing a
/// request, unless that one has an `/Ask` open, so connections that trickle
/// or say nothing can't lock real senders out (SEC-10).
#[derive(Default)]
struct Slots {
    next: u64,
    held: HashMap<u64, Slot>,
}

struct Slot {
    peer: Ipv6Addr,
    /// When the connection opened or last answered a request.
    progress: Instant,
    /// An `/Ask` is open on it: prompting, or accepted and not yet uploaded.
    busy: bool,
    abort: Option<AbortHandle>,
}

impl Slots {
    /// A slot for a connection from `peer`, evicting another if all are
    /// taken, or `None` if there's no room.
    fn admit(&mut self, peer: Ipv6Addr, max: usize) -> Option<u64> {
        if self.held.values().filter(|s| s.peer == peer).count() >= MAX_PER_PEER {
            return None;
        }
        if self.held.len() >= max {
            let (&key, _) = self
                .held
                .iter()
                .filter(|(_, s)| !s.busy)
                .min_by_key(|(_, s)| s.progress)?;
            let slot = self.held.remove(&key)?;
            tracing::debug!(peer = %slot.peer, "closing a quiet connection to make room");
            if let Some(abort) = slot.abort {
                abort.abort();
            }
        }
        let key = self.next;
        self.next += 1;
        self.held.insert(
            key,
            Slot {
                peer,
                progress: Instant::now(),
                busy: false,
                abort: None,
            },
        );
        Some(key)
    }
}

/// A connection's slot, given back when its task ends or is aborted.
struct Held {
    slots: Arc<Mutex<Slots>>,
    key: u64,
}

impl Held {
    fn update(&self, f: impl FnOnce(&mut Slot)) {
        if let Some(slot) = self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held
            .get_mut(&self.key)
        {
            f(slot);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held
            .remove(&self.key);
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        for slot in self
            .slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .held
            .values()
        {
            if let Some(abort) = &slot.abort {
                abort.abort();
            }
        }
    }
}

impl Receiver {
    /// Listens on `addr`, a link-local address with its scope (NET-2).
    pub async fn bind(
        addr: SocketAddrV6,
        identity: &Identity,
        options: Options,
    ) -> io::Result<(Self, mpsc::Receiver<ReceiverEvent>)> {
        let listener = TcpListener::bind(addr).await?;
        let acceptor = TlsAcceptor::from(tls::server(identity, options.config.contacts_only)?);
        let (events, rx) = mpsc::channel(64);
        let config = Arc::new(options.config.clone());
        Ok((
            Receiver {
                listener,
                acceptor,
                options: Arc::new(options),
                config,
                events,
                ids: Arc::new(AtomicU64::new(1)),
                slots: Arc::default(),
            },
            rx,
        ))
    }

    pub fn local_addr(&self) -> io::Result<SocketAddrV6> {
        match self.listener.local_addr()? {
            std::net::SocketAddr::V6(addr) => Ok(addr),
            std::net::SocketAddr::V4(_) => Err(io::Error::other("not IPv6")),
        }
    }

    /// Serves until the event receiver is dropped. A failed connection never
    /// stops the server (SEC-8).
    pub async fn run(self) {
        loop {
            let accepted = tokio::select! {
                accepted = self.listener.accept() => accepted,
                () = self.events.closed() => return,
            };
            let Ok((stream, peer)) = accepted else {
                // Out of descriptors, say: back off rather than spin.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let std::net::SocketAddr::V6(peer) = peer else {
                continue;
            };
            let max = self.options.max_connections;
            let Some(key) = self
                .slots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .admit(*peer.ip(), max)
            else {
                continue;
            };
            let held = Held {
                slots: self.slots.clone(),
                key,
            };
            let task = Task {
                acceptor: self.acceptor.clone(),
                options: self.options.clone(),
                config: self.config.clone(),
                events: self.events.clone(),
                ids: self.ids.clone(),
                peer,
            };
            let handle = tokio::spawn(async move {
                if let Err(e) = task.run(stream, &held).await {
                    tracing::debug!(%peer, "connection ended: {e}");
                }
            });
            let abort = handle.abort_handle();
            if let Some(slot) = self
                .slots
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .held
                .get_mut(&key)
            {
                slot.abort = Some(abort);
            }
        }
    }
}

#[cfg(test)]
mod tests;

mod connections;
use connections::Task;
