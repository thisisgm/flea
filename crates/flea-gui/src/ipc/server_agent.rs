use super::{ClientGuard, DeadlineStream};
use async_channel::{Receiver, Sender};
use flea::ipc::{
    agent_wire::{self as rpc, Error, ReadError, Request, Response},
    wire,
};
use flea::jsondoc::Json;
use std::io::{self, BufReader};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

pub(super) const MAX_AGENT_CLIENTS: usize = 8;
const AGENT_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct Clients {
    pub(super) legacy: Arc<AtomicUsize>,
    pub(super) agents: Arc<AtomicUsize>,
    idle: Sender<()>,
    role: &'static str,
    idle_timeout: Option<Duration>,
}

impl Clients {
    pub(super) fn new(role: &'static str) -> (Self, Receiver<()>) {
        Self::with_idle_timeout(role, Some(AGENT_IDLE_TIMEOUT))
    }

    pub(super) fn with_idle_timeout(
        role: &'static str,
        idle_timeout: Option<Duration>,
    ) -> (Self, Receiver<()>) {
        let (idle, receiver) = async_channel::bounded(1);
        (
            Self {
                legacy: Default::default(),
                agents: Default::default(),
                idle,
                role,
                idle_timeout,
            },
            receiver,
        )
    }
}

pub(super) fn serve(
    mut input: BufReader<DeadlineStream<'_>>,
    first: Result<Request, ReadError>,
    slot: Option<ClientGuard>,
    clients: &Clients,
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
    while !stopping.load(Ordering::Acquire) {
        let (id, outcome, close) = match received {
            Ok(request) => (
                request.id,
                dispatch(&request.method, request.params, clients.role),
                false,
            ),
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

fn dispatch(method: &str, params: Option<Json>, role: &str) -> Result<Json, Error> {
    if !matches!(method, "agent.hello" | "agent.ping") {
        return Err(Error::new(rpc::METHOD_NOT_FOUND, "Method not found"));
    }
    if params.is_some_and(|params| match params {
        Json::Arr(fields) => !fields.is_empty(),
        Json::Obj(fields) => !fields.is_empty(),
        _ => true,
    }) {
        return Err(Error::new(rpc::INVALID_PARAMS, "Invalid params"));
    }
    if method == "agent.ping" {
        return Ok(Json::Str("pong".into()));
    }
    Ok(Json::Obj(vec![
        ("protocol".into(), Json::Str("flea-agent".into())),
        ("version".into(), Json::Num("1".into())),
        ("pid".into(), Json::Num(std::process::id().to_string())),
        (
            "app_version".into(),
            Json::Str(env!("CARGO_PKG_VERSION").into()),
        ),
        ("role".into(), Json::Str(role.into())),
        (
            "policy".into(),
            Json::Obj(vec![
                ("tier0".into(), Json::Bool(false)),
                ("tier1".into(), Json::Bool(false)),
                ("tier2".into(), Json::Bool(false)),
            ]),
        ),
        ("revision".into(), Json::Num("0".into())),
        ("presented_frame".into(), Json::Num("0".into())),
    ]))
}
