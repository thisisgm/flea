use async_channel::{Receiver, Sender};
use flea::i18n::I18n;
use flea::ipc::{
    agent_wire::{self, ReadError},
    endpoint::{self, Endpoint},
    wire::{self, Incoming, Reply, Request},
};
use flea::jsondoc::Json;
use std::io::{self, BufReader};
#[cfg(unix)]
use std::net::Shutdown;
#[cfg(not(unix))]
use std::net::TcpStream as UnixStream;
#[cfg(unix)]
use std::os::fd::OwnedFd;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc, OnceLock,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[path = "server_agent.rs"]
mod agent;
#[path = "server_stream.rs"]
mod stream;
use agent::Clients;
use stream::DeadlineStream;

const CLIENT_LIMIT: usize = 32;
const READ_BUFFER_BYTES: usize = 4096;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);
// A plugin action waits for its plugin to start and the menu to validate the row; the caller's own bound is five seconds.
const ACTION_TIMEOUT: Duration = Duration::from_secs(4);

pub struct AgentRequest {
    pub client_id: u64,
    pub method: String,
    pub params: Option<Json>,
    pub answer: mpsc::SyncSender<Result<Json, agent_wire::Error>>,
}

impl AgentRequest {
    #[doc(hidden)]
    pub fn reply_from_browser_fixture(self) {
        let outcome = if self.method == "agent.hello" {
            crate::agent::expect_empty_params(self.params.as_ref())
                .map(|()| crate::agent::hello_payload("browser", 0, 0))
        } else {
            Err(agent_wire::Error::new(
                agent_wire::METHOD_NOT_FOUND,
                "Method not found",
            ))
        };
        let _ = self.answer.try_send(outcome);
    }
}

pub enum Event {
    Call {
        request: Request,
        answer: mpsc::SyncSender<Answer>,
    },
    AgentCall(AgentRequest),
    AgentDisconnect {
        client_id: u64,
    },
    Quit,
}

#[derive(Debug)]
pub struct Answer {
    pub reply: Reply,
    pub quit: bool,
}

pub struct Server {
    endpoint: Endpoint,
    stopping: Arc<AtomicBool>,
    // The listening socket again, made at bind so that shutdown needs no free descriptor.
    #[cfg(unix)]
    wake: UnixStream,
    worker: Option<JoinHandle<()>>,
    pub events: Receiver<Event>,
    // A coalesced signal on the last disconnect, independent of the legacy event queue.
    pub agent_idle: Receiver<()>,
    agent_clients: Arc<AtomicUsize>,
}

impl Server {
    // Bind before entering the GUI event loop; no filesystem operation runs on a frame.
    pub fn bind(runtime: &Path) -> io::Result<Self> {
        Self::serve(Endpoint::bind(runtime)?, Clients::new())
    }

    // A file chooser's endpoint, under the role default routing skips.
    pub fn bind_picker(runtime: &Path) -> io::Result<Self> {
        Self::serve(Endpoint::bind_picker(runtime)?, Clients::new())
    }

    fn serve(endpoint: Endpoint, connections: (Clients, Receiver<()>)) -> io::Result<Self> {
        let listener = endpoint.listener.try_clone()?;
        #[cfg(unix)]
        let wake = UnixStream::from(OwnedFd::from(endpoint.listener.try_clone()?));
        // Defer catalog loading until the first IPC client connects so startup does not parse catalogs twice.
        let i18n: Arc<OnceLock<Arc<I18n>>> = Arc::new(OnceLock::new());
        let stopping = Arc::new(AtomicBool::new(false));
        let stopped = stopping.clone();
        let (requests, events) = async_channel::bounded(CLIENT_LIMIT);
        let (clients, agent_idle) = connections;
        let clients = Arc::new(clients);
        let agent_clients = clients.agents.clone();
        let worker = thread::Builder::new()
            .name("flea-ipc".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    if endpoint::verify_peer(&stream).is_err() {
                        continue;
                    }
                    let Some(pending) = ClientGuard::acquire(&clients.legacy, CLIENT_LIMIT) else {
                        continue;
                    };
                    let (clients, requests, i18n, stopped) = (
                        clients.clone(),
                        requests.clone(),
                        i18n.clone(),
                        stopped.clone(),
                    );
                    let _ =
                        thread::Builder::new()
                            .name("flea-ipc-client".into())
                            .spawn(move || {
                                let i18n = i18n.get_or_init(|| Arc::new(I18n::default()));
                                let _ = serve(stream, &requests, i18n, &clients, pending, &stopped);
                            });
                }
            })?;
        Ok(Self {
            endpoint,
            stopping,
            #[cfg(unix)]
            wake,
            worker: Some(worker),
            events,
            agent_idle,
            agent_clients,
        })
    }

    pub fn agents_idle(&self) -> bool {
        self.agent_clients.load(Ordering::Acquire) == 0
    }

    pub fn path(&self) -> &Path {
        &self.endpoint.path
    }
}

struct ClientGuard {
    count: Arc<AtomicUsize>,
    idle: Option<Sender<()>>,
}

impl ClientGuard {
    fn acquire(count: &Arc<AtomicUsize>, limit: usize) -> Option<Self> {
        count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                (used < limit).then_some(used + 1)
            })
            .ok()?;
        Some(Self {
            count: count.clone(),
            idle: None,
        })
    }
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        let last = self.count.fetch_sub(1, Ordering::AcqRel) == 1;
        if let Some(idle) = self.idle.as_ref().filter(|_| last) {
            let _ = idle.try_send(());
        }
    }
}

fn serve(
    mut stream: UnixStream,
    requests: &Sender<Event>,
    i18n: &I18n,
    clients: &Clients,
    pending: ClientGuard,
    stopping: &AtomicBool,
) -> io::Result<()> {
    let mut input = BufReader::with_capacity(READ_BUFFER_BYTES, DeadlineStream::new(&stream, i18n));
    match wire::read_incoming(&mut input) {
        Incoming::Agent(Err(ReadError::Io(error))) => Err(error),
        Incoming::Agent(first) => {
            let slot = ClientGuard::acquire(&clients.agents, agent::MAX_AGENT_CLIENTS);
            // A rejected connection keeps its admission slot until its error is written.
            let _rejection = if slot.is_none() {
                Some(pending)
            } else {
                drop(pending);
                None
            };
            agent::serve(input, first, slot, clients, requests, stopping)
        }
        Incoming::Legacy(request) => {
            let _slot = pending;
            serve_legacy(&mut stream, request, requests, i18n)
        }
    }
}

fn serve_legacy(
    stream: &mut UnixStream,
    request: io::Result<Request>,
    requests: &Sender<Event>,
    i18n: &I18n,
) -> io::Result<()> {
    stream.set_write_timeout(Some(CLIENT_TIMEOUT))?;
    let request = match request {
        Ok(request) => request,
        Err(error) => {
            let message = if wire::is_long_line(&error) {
                i18n.tr("ipc.line_too_long")
            } else {
                error.to_string()
            };
            return wire::write_line(
                stream,
                &Reply::error(2, i18n.tr_args("ipc.invalid_request", &[&message])).encode(),
            );
        }
    };
    if request == Request::Show {
        return wire::write_line(stream, &flea::ipc::registry::show().encode());
    }
    let wait = match &request {
        Request::Call { function, .. } if function == "runAction" => ACTION_TIMEOUT,
        _ => CLIENT_TIMEOUT,
    };
    let (answer, incoming) = mpsc::sync_channel(1);
    if requests.try_send(Event::Call { request, answer }).is_err() {
        return wire::write_line(
            stream,
            &Reply::error(255, i18n.tr("ipc.window_busy")).encode(),
        );
    }
    let answer = incoming
        .recv_timeout(wait)
        .map_err(|error| io::Error::new(io::ErrorKind::TimedOut, error))?;
    let result = wire::write_line(stream, &answer.reply.encode());
    // Quit only after the reply is flushed; a disconnected caller cannot hold shutdown hostage.
    if answer.quit {
        let _ = requests.send_blocking(Event::Quit);
    }
    result
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // Through the descriptor, because somebody can remove or rename the path while the window is open. It ends the wait in accept.
        #[cfg(unix)]
        let _ = self.wake.shutdown(Shutdown::Both);
        #[cfg(not(unix))]
        if let Ok(addr) = self.endpoint.listener.local_addr() {
            let _ = UnixStream::connect(addr);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "server_fixture_child_tests.rs"]
mod fixture_child;

#[cfg(test)]
#[path = "server_agent_tests.rs"]
mod agent_tests;

#[cfg(test)]
#[path = "server_drop_tests.rs"]
mod drop_tests;
