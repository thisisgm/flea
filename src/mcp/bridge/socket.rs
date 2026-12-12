use super::super::{number, shutdown::Shutdown, ToolResult};
use crate::ipc::{agent_wire as rpc, connect, endpoint, wire};
use crate::jsondoc::Json;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

// Requests on a connection are strictly sequential.
pub(super) const REQUEST_ID: u8 = 1;

pub(super) struct Agent(BufReader<DeadlineSocket>);

impl Agent {
    pub(super) fn open(pid: u32, path: &Path, timeout: Duration) -> io::Result<Self> {
        let socket = connect::with_timeout(path, timeout)?;
        if endpoint::verify_peer(&socket)?.pid != pid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC peer PID does not match the endpoint",
            ));
        }
        Ok(Self(BufReader::new(DeadlineSocket {
            socket: Arc::new(socket),
            deadline: Instant::now(),
            wrote_request: false,
        })))
    }

    pub(super) fn wrote_request(&self) -> bool {
        self.0.get_ref().wrote_request
    }

    pub(super) fn exchange(
        &mut self,
        line: &str,
        write_timeout: Duration,
        read_timeout: Duration,
        wait: Option<(Instant, &Shutdown)>,
    ) -> io::Result<ToolResult> {
        self.0.get_mut().wrote_request = false;
        match wait {
            Some((deadline, shutdown)) => {
                let socket = Arc::clone(&self.0.get_ref().socket);
                shutdown.wait(socket, || {
                    self.request(line, write_timeout, read_timeout, Some(deadline))
                })
            }
            None => self.request(line, write_timeout, read_timeout, None),
        }
    }

    fn request(
        &mut self,
        line: &str,
        write_timeout: Duration,
        read_timeout: Duration,
        overall_deadline: Option<Instant>,
    ) -> io::Result<ToolResult> {
        let write_deadline = Instant::now() + write_timeout;
        let socket = self.0.get_mut();
        socket.deadline =
            overall_deadline.map_or(write_deadline, |deadline| deadline.min(write_deadline));
        wire::write_line(socket, line)?;
        socket.deadline = overall_deadline.unwrap_or_else(|| Instant::now() + read_timeout);
        let reply = rpc::read_reply(&mut self.0).map_err(|error| match error {
            rpc::ReadError::Closed => {
                io::Error::new(io::ErrorKind::UnexpectedEof, "Window IPC closed")
            }
            rpc::ReadError::Io(error) => error,
            rpc::ReadError::Protocol(fault) => {
                io::Error::new(io::ErrorKind::InvalidData, fault.error.message)
            }
        })?;
        decode_reply(reply)
    }
}

// Sample input: {"jsonrpc":"2.0","id":1,"result":{"revision":8}}
fn decode_reply(reply: Json) -> io::Result<ToolResult> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid window IPC reply");
    if reply.get("jsonrpc").and_then(Json::as_str) != Some(rpc::VERSION)
        || reply.get("id") != Some(&number(REQUEST_ID))
    {
        return Err(invalid());
    }
    let Json::Obj(fields) = reply else {
        return Err(invalid());
    };
    let mut payloads = fields
        .into_iter()
        .filter_map(|(name, value)| match name.as_str() {
            "result" => Some(Ok(value)),
            "error" if valid_error(&value) => Some(Err(value)),
            "error" => Some(Err(Json::Null)),
            _ => None,
        });
    match (payloads.next(), payloads.next()) {
        (Some(Err(Json::Null)) | None, _) | (_, Some(_)) => Err(invalid()),
        (Some(outcome), None) => Ok(outcome),
    }
}

// Sample input: {"code":-32000,"message":"Window busy"}
fn valid_error(value: &Json) -> bool {
    matches!(value.get("code"), Some(Json::Num(code)) if code.parse::<i32>().is_ok())
        && value.get("message").and_then(Json::as_str).is_some()
}

struct DeadlineSocket {
    socket: Arc<UnixStream>,
    deadline: Instant,
    wrote_request: bool,
}

impl DeadlineSocket {
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Window IPC timed out"))
    }
}

impl Read for DeadlineSocket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.socket.set_read_timeout(Some(self.remaining()?))?;
        self.socket.as_ref().read(bytes)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        let written = self.socket.as_ref().write(bytes)?;
        self.wrote_request |= written != 0;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.as_ref().flush()
    }
}
