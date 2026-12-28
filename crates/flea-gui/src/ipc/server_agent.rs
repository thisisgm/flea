use super::{AgentRequest, ClientGuard, DeadlineStream, Event, CLIENT_TIMEOUT};
use async_channel::{Receiver, Sender, TrySendError};
use flea::ipc::{
    agent_wire::{self as rpc, Error, ReadError, Request, Response},
    wire,
};
use flea::jsondoc::Json;
use std::ffi::c_int;
use std::io::{self, BufReader};
#[cfg(unix)]
use std::os::{fd::AsRawFd, unix::net::UnixStream};
#[cfg(not(unix))]
use std::net::TcpStream as UnixStream;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc::{self, RecvTimeoutError},
    Arc,
};
use std::time::{Duration, Instant};

pub(super) const MAX_AGENT_CLIENTS: usize = 8;
const AGENT_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const WAIT_POLL_SLICE: Duration = Duration::from_millis(250);
const WAIT_HEADROOM: Duration = Duration::from_secs(1);

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLERR: i16 = 0x0008;
const POLLHUP: i16 = 0x0010;
const POLLNVAL: i16 = 0x0020;

pub(super) struct Clients {
    pub(super) legacy: Arc<AtomicUsize>,
    pub(super) agents: Arc<AtomicUsize>,
    next_id: AtomicU64,
    idle: Sender<()>,
    idle_timeout: Duration,
}

impl Clients {
    pub(super) fn new() -> (Self, Receiver<()>) {
        Self::with_idle_timeout(AGENT_IDLE_TIMEOUT)
    }

    pub(super) fn with_idle_timeout(idle_timeout: Duration) -> (Self, Receiver<()>) {
        let (idle, receiver) = async_channel::bounded(1);
        (
            Self {
                legacy: Default::default(),
                agents: Default::default(),
                next_id: AtomicU64::new(1),
                idle,
                idle_timeout,
            },
            receiver,
        )
    }

    fn alloc_client_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }
}

struct DisconnectGuard<'a> {
    client_id: u64,
    requests: &'a Sender<Event>,
    engaged: bool,
}

impl Drop for DisconnectGuard<'_> {
    fn drop(&mut self) {
        if self.engaged {
            let _ = self.requests.send_blocking(Event::AgentDisconnect {
                client_id: self.client_id,
            });
        }
    }
}

pub(super) fn serve(
    mut input: BufReader<DeadlineStream<'_>>,
    first: Result<Request, ReadError>,
    slot: Option<ClientGuard>,
    clients: &Clients,
    requests: &Sender<Event>,
    stopping: &AtomicBool,
) -> io::Result<()> {
    let reader = input.get_ref();
    let mut output = DeadlineStream::new(reader.stream, reader.i18n);
    let mut received = first;
    let Some(mut slot) = slot else {
        let id = match received {
            Ok(request) => request.id,
            Err(ReadError::Protocol(fault)) => fault.id,
            Err(_) => None,
        };
        if let Some(id) = id {
            let outcome = Err(Error::new(rpc::OVERLOADED, "Too many agent clients"));
            reply(&mut output, Response { id, outcome })?;
        }
        return Ok(());
    };
    slot.idle = Some(clients.idle.clone());
    let mut disconnect = DisconnectGuard {
        client_id: clients.alloc_client_id(),
        requests,
        engaged: false,
    };
    while !stopping.load(Ordering::Acquire) {
        let (id, outcome, close) = match received {
            Ok(request) => {
                let outcome = if request.method == "agent.ping" {
                    dispatch_ping(request.params.as_ref())
                } else {
                    disconnect.engaged = true;
                    let Some(outcome) = forward_to_ui(
                        disconnect.client_id,
                        request.method,
                        request.params,
                        requests,
                        stopping,
                        output.stream,
                    ) else {
                        break;
                    };
                    outcome
                };
                (request.id, outcome, false)
            }
            Err(ReadError::Protocol(fault)) => {
                let close = fault.closes_connection();
                (fault.id, Err(fault.error), close)
            }
            Err(ReadError::Closed) => break,
            Err(ReadError::Io(error)) => return Err(error),
        };
        if let Some(id) = id {
            reply(&mut output, Response { id, outcome })?;
        }
        if close || !DeadlineStream::wait_for_frame(&mut input, clients.idle_timeout, stopping)? {
            break;
        }
        input.get_mut().restart();
        received = rpc::read_request(&mut input);
    }
    Ok(())
}

fn reply(output: &mut DeadlineStream<'_>, response: Response) -> io::Result<()> {
    output.restart();
    wire::write_line(output, &response.encode())
}

fn dispatch_ping(params: Option<&Json>) -> Result<Json, Error> {
    crate::agent::expect_empty_params(params)?;
    Ok(Json::Str("pong".into()))
}

fn forward_to_ui(
    client_id: u64,
    method: String,
    params: Option<Json>,
    requests: &Sender<Event>,
    stopping: &AtomicBool,
    stream: &UnixStream,
) -> Option<Result<Json, Error>> {
    let wait_budget = if method == "agent.wait" {
        Duration::from_millis(crate::agent::wait::transport_timeout_ms(params.as_ref()))
            + WAIT_HEADROOM
    } else {
        CLIENT_TIMEOUT
    };
    let (answer, incoming) = mpsc::sync_channel(1);
    let call = Event::AgentCall(AgentRequest {
        client_id,
        method,
        params,
        answer,
    });
    match requests.try_send(call) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => {
            return Some(Err(Error::new(rpc::OVERLOADED, "Window busy")));
        }
        Err(TrySendError::Closed(_)) => {
            return Some(Err(Error::new(rpc::SHUTDOWN, "Window shutting down")));
        }
    }
    let deadline = Instant::now() + wait_budget;
    let outcome = loop {
        if stopping.load(Ordering::Acquire) {
            break Err(Error::new(rpc::SHUTDOWN, "Window shutting down"));
        }
        if peer_hung_up(stream) {
            return None;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break Err(Error::new(rpc::TIMEOUT, "Request timed out"));
        }
        match incoming.recv_timeout(remaining.min(WAIT_POLL_SLICE)) {
            Ok(outcome) => break outcome,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                break Err(Error::new(rpc::SHUTDOWN, "Window shutting down"));
            }
        }
    };
    Some(outcome)
}

#[cfg(unix)]
fn peer_hung_up(stream: &UnixStream) -> bool {
    // Hangup and error are returned with events == 0. A write-half close can still receive replies.
    let mut fd = PollFd {
        fd: stream.as_raw_fd(),
        events: 0,
        revents: 0,
    };
    // SAFETY: fd is a valid writable PollFd, the count is one, and timeout zero never blocks.
    let ready = unsafe { poll(&mut fd, 1, 0) };
    ready > 0 && fd.revents & (POLLHUP | POLLERR | POLLNVAL) != 0
}

#[cfg(not(unix))]
fn peer_hung_up(_stream: &UnixStream) -> bool {
    false
}
