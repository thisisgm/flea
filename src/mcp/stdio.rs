use super::shutdown::{Shutdown, WaitCancelled};
use super::{bridge::Bridge, catalog, object, string, tool_error, Options, ToolResult};
use crate::ipc::agent_wire::{self as rpc, Error, Fault, Id, Request};
use crate::jsondoc::{self, Json};
use std::ffi::{c_int, c_short};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::sync::{
    mpsc::{self, SyncSender, TrySendError},
    Arc, Mutex,
};
use std::thread;

pub(super) const MAX_STDIN_LINE_BYTES: usize = 1024 * 1024;
const MAX_PENDING_TOOL_CALLS: usize = 16;
const DEFAULT_PROTOCOL: &str = "2025-03-26";
const FIRST_PROTOCOL: &str = "2024-11-05";
const POLLIN: c_short = 1;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
}

#[cfg(test)]
const _: () = {
    assert!(std::mem::size_of::<PollFd>() == std::mem::size_of::<libc::pollfd>());
    assert!(std::mem::align_of::<PollFd>() == std::mem::align_of::<libc::pollfd>());
    assert!(POLLIN == libc::POLLIN);
};

pub(super) fn serve_stdin(options: Options) -> io::Result<()> {
    let (wake, worker_lifetime) = UnixStream::pair()?;
    let stdin = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let input = BufReader::new(StdinInput { stdin, wake });
    serve(input, io::stdout(), options, Some(worker_lifetime))
}

struct StdinInput {
    stdin: File,
    wake: UnixStream,
}

impl Read for StdinInput {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let mut events = [self.stdin.as_raw_fd(), self.wake.as_raw_fd()].map(|fd| PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        });
        // SAFETY: Both descriptors are live and events contains two initialized pollfd entries.
        if unsafe { poll(events.as_mut_ptr(), events.len(), -1) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if events[1].revents != 0 {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "MCP tool worker stopped",
            ));
        }
        self.stdin.read(bytes)
    }
}

// Sample input: {"jsonrpc":"2.0","id":1,"method":"ping"} followed by a newline.
pub(super) fn serve(
    input: impl BufRead,
    output: impl Write + Send,
    options: Options,
    worker_lifetime: Option<UnixStream>,
) -> io::Result<()> {
    let output = Mutex::new(output);
    let shutdown = Shutdown::default();
    let (send, receive) = mpsc::sync_channel::<Job>(MAX_PENDING_TOOL_CALLS);
    thread::scope(|scope| {
        let output = &output;
        let shutdown = &shutdown;
        let worker = scope.spawn(move || {
            // Closing this end wakes a reader blocked in poll, including during unwinding.
            let _worker_lifetime = worker_lifetime;
            let mut bridge = Bridge::new(options, shutdown);
            for Job { call, target } in receive {
                let result = match bridge.call(call.tool, call.arguments) {
                    Some(result) => result,
                    None if matches!(target, Target::Single) => continue,
                    // Resolve the batch slot so its other replies can be written.
                    None => Err(tool_error("IPC_ERROR", WaitCancelled.to_string())),
                };
                let result = tool_result(result);
                target.write(rpc::encode_response(call.id, Ok(result)), output)?;
            }
            Ok(())
        });
        let input_result = read_frames(input, output, &send);
        shutdown.stop();
        drop(send);
        let worker_result = worker
            .join()
            .map_err(|_| io::Error::other("MCP tool worker panicked"))?;
        // The wakeup and disconnected queue use BrokenPipe to stop input.
        match input_result {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
            result => worker_result.and(result),
        }
    })
}

// Sample input: {"jsonrpc":"2.0","id":1,"method":"ping"} followed by a newline.
fn read_frames(
    mut input: impl BufRead,
    output: &Mutex<impl Write>,
    send: &SyncSender<Job>,
) -> io::Result<()> {
    let mut initialized = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take((MAX_STDIN_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size > MAX_STDIN_LINE_BYTES {
            write_fault(Fault::invalid("Request line is too long"), output)?;
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            continue;
        }
        match decode(&line) {
            Ok(Json::Arr(batch)) if !batch.is_empty() => {
                write_batch(batch, initialized, output, send)?
            }
            Ok(value) => {
                if let Some(response) = respond(value, &mut initialized, false) {
                    response.send(Target::Single, output, send)?;
                }
            }
            Err(fault) => write_fault(fault, output)?,
        }
    }
}

// Sample input: b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n".
fn decode(line: &[u8]) -> Result<Json, Fault> {
    if !line.ends_with(b"\n") {
        return Err(Fault::parse());
    }
    let text = rpc::validate_text(line)?;
    jsondoc::parse(text).map_err(|_| Fault::parse())
}

fn write_fault(fault: Fault, output: &Mutex<impl Write>) -> io::Result<()> {
    if let Some(id) = fault.id {
        Target::Single.write(rpc::encode_response(id, Err(fault.error)), output)?;
    }
    Ok(())
}

fn write_batch(
    batch: Vec<Json>,
    mut initialized: bool,
    output: &Mutex<impl Write>,
    send: &SyncSender<Job>,
) -> io::Result<()> {
    let responses = batch
        .into_iter()
        .filter_map(|value| respond(value, &mut initialized, true))
        .collect::<Vec<_>>();
    if responses.is_empty() {
        return Ok(());
    }
    let batch = Arc::new(Mutex::new(Batch {
        remaining: responses.len(),
        replies: vec![String::new(); responses.len()],
    }));
    for (index, response) in responses.into_iter().enumerate() {
        response.send(Target::Batch(Arc::clone(&batch), index), output, send)?;
    }
    Ok(())
}

struct Call {
    id: Id,
    tool: &'static catalog::Tool,
    arguments: Option<Json>,
}

struct Job {
    call: Call,
    target: Target,
}

enum Response {
    Immediate(String),
    Tool(Call),
}

impl Response {
    fn send(
        self,
        target: Target,
        output: &Mutex<impl Write>,
        send: &SyncSender<Job>,
    ) -> io::Result<()> {
        match self {
            Self::Immediate(reply) => target.write(reply, output),
            Self::Tool(call) => match send.try_send(Job { call, target }) {
                Ok(()) => Ok(()),
                Err(TrySendError::Full(Job { call, target })) => {
                    let error = Error::new(rpc::OVERLOADED, "MCP tool queue is full");
                    target.write(rpc::encode_response(call.id, Err(error)), output)
                }
                Err(TrySendError::Disconnected(_)) => Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "MCP tool worker disconnected",
                )),
            },
        }
    }
}

enum Target {
    Single,
    Batch(Arc<Mutex<Batch>>, usize),
}

struct Batch {
    remaining: usize,
    replies: Vec<String>,
}

impl Target {
    fn write(self, reply: String, output: &Mutex<impl Write>) -> io::Result<()> {
        match self {
            Self::Single => {
                let mut output = output
                    .lock()
                    .map_err(|_| io::Error::other("MCP stdout lock poisoned"))?;
                output.write_all(reply.as_bytes())?;
                output.flush()
            }
            Self::Batch(batch, index) => {
                let replies = {
                    let mut batch = batch
                        .lock()
                        .map_err(|_| io::Error::other("MCP response batch lock poisoned"))?;
                    batch.replies[index] = reply;
                    batch.remaining -= 1;
                    if batch.remaining != 0 {
                        return Ok(());
                    }
                    std::mem::take(&mut batch.replies)
                };
                let mut output = output
                    .lock()
                    .map_err(|_| io::Error::other("MCP stdout lock poisoned"))?;
                for (index, mut reply) in replies.into_iter().enumerate() {
                    reply.pop();
                    output.write_all(if index == 0 { b"[" } else { b"," })?;
                    output.write_all(reply.as_bytes())?;
                }
                output.write_all(b"]\n")?;
                output.flush()
            }
        }
    }
}

// Sample input: {"jsonrpc":"2.0","id":1,"method":"tools/list"}
fn respond(value: Json, initialized: &mut bool, in_batch: bool) -> Option<Response> {
    let request = match Request::from_json(value) {
        Ok(request) => request,
        Err(fault) => {
            return Some(Response::Immediate(rpc::encode_response(
                fault.id?,
                Err(fault.error),
            )));
        }
    };
    let id = request.id?;
    let outcome = match request.method.as_str() {
        "initialize" if in_batch => Err(Error::new(
            rpc::INVALID_REQUEST,
            "Initialize must be sent outside a batch",
        )),
        "initialize" if *initialized => {
            Err(Error::new(rpc::INVALID_REQUEST, "Already initialized"))
        }
        "initialize" => initialize(request.params.as_ref()).inspect(|_| *initialized = true),
        "tools/list" | "tools/call" if !*initialized => Err(Error::new(
            rpc::INVALID_REQUEST,
            "Initialize before using tools",
        )),
        "ping" | "tools/list" if matches!(request.params, Some(Json::Arr(_))) => {
            Err(Error::new(rpc::INVALID_PARAMS, "Params must be an object"))
        }
        "ping" => Ok(object([])),
        "tools/list" => Ok(catalog::list()),
        "tools/call" => match catalog::call(request.params) {
            Ok((tool, arguments)) => {
                return Some(Response::Tool(Call {
                    id,
                    tool,
                    arguments,
                }))
            }
            Err(error) => Err(error),
        },
        _ => Err(Error::new(rpc::METHOD_NOT_FOUND, "Method not found")),
    };
    Some(Response::Immediate(rpc::encode_response(id, outcome)))
}

// Sample input: {"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"client","version":"1"}}
fn initialize(params: Option<&Json>) -> Result<Json, Error> {
    let invalid = || {
        Error::new(
            rpc::INVALID_PARAMS,
            "initialize needs protocolVersion, capabilities, and clientInfo with name and version",
        )
    };
    let params = params.ok_or_else(invalid)?;
    let requested = params
        .get("protocolVersion")
        .and_then(Json::as_str)
        .ok_or_else(invalid)?;
    let client = params.get("clientInfo").ok_or_else(invalid)?;
    if params
        .get("capabilities")
        .and_then(Json::as_object)
        .is_none()
        || client.get("name").and_then(Json::as_str).is_none()
        || client.get("version").and_then(Json::as_str).is_none()
    {
        return Err(invalid());
    }
    let protocol = match requested {
        FIRST_PROTOCOL => FIRST_PROTOCOL,
        _ => DEFAULT_PROTOCOL,
    };
    Ok(object([
        ("protocolVersion", string(protocol)),
        ("capabilities", object([("tools", object([]))])),
        (
            "serverInfo",
            object([
                ("name", string("flea")),
                ("version", string(env!("CARGO_PKG_VERSION"))),
            ]),
        ),
    ]))
}

fn tool_result(result: ToolResult) -> Json {
    let failed = result.is_err();
    let value = result.unwrap_or_else(|error| error);
    let content = Json::Arr(vec![object([
        ("type", string("text")),
        ("text", string(jsondoc::render_compact(&value))),
    ])]);
    if failed {
        object([("content", content), ("isError", Json::Bool(true))])
    } else {
        object([("content", content)])
    }
}
