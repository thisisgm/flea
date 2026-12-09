use super::agent_wire::{self, ReadError};
use crate::json::escape;
use crate::jsondoc::{self, Json};
use std::io::{self, BufRead, Write};

#[path = "wire_frame.rs"]
mod frame;
pub use frame::is_long_line;
pub(super) use frame::read_agent_frame;
use frame::{agent_frame_error, line_too_long, read_frame};

pub const REQUEST_LIMIT: usize = 64 * 1024;
pub const REPLY_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Request {
    Show,
    Call {
        target: String,
        function: String,
        arguments: Vec<String>,
    },
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Reply {
    pub fn value(value: impl Into<String>) -> Self {
        Self {
            code: 0,
            stdout: format!("{}\n", value.into()),
            stderr: String::new(),
        }
    }

    pub fn error(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            stdout: String::new(),
            stderr: format!("{}\n", message.into()),
        }
    }

    pub fn encode(&self) -> String {
        format!(
            "{{\"code\":{},\"stdout\":\"{}\",\"stderr\":\"{}\"}}\n",
            self.code,
            escape(&self.stdout),
            escape(&self.stderr)
        )
    }

    pub fn decode(line: &str) -> Result<Self, String> {
        let value = jsondoc::parse(line)?;
        let code = match value.get("code") {
            Some(Json::Num(code)) => code
                .parse::<u8>()
                .map(i32::from)
                .map_err(|e| e.to_string())?,
            _ => return Err("IPC reply needs an exit code".into()),
        };
        Ok(Self {
            code,
            stdout: string(&value, "stdout")?,
            stderr: string(&value, "stderr")?,
        })
    }
}

impl Request {
    pub fn encode(&self) -> String {
        match self {
            Self::Show => "{\"show\":true}\n".into(),
            Self::Call {
                target,
                function,
                arguments,
            } => {
                let mut fields = vec![target.as_str(), function.as_str()];
                fields.extend(arguments.iter().map(String::as_str));
                let fields = fields
                    .into_iter()
                    .map(|s| format!("\"{}\"", escape(s)))
                    .collect::<Vec<_>>();
                format!("{{\"call\":[{}]}}\n", fields.join(","))
            }
        }
    }

    pub fn decode(line: &str) -> Result<Self, String> {
        Self::from_json(jsondoc::parse(line)?)
    }

    fn from_json(value: Json) -> Result<Self, String> {
        let fields = value.as_object().ok_or("IPC request must be an object")?;
        if fields.len() != 1 {
            return Err("IPC request needs exactly one operation".into());
        }
        if value.get("show").and_then(Json::as_bool) == Some(true) {
            return Ok(Self::Show);
        }
        let fields = value
            .get("call")
            .and_then(Json::as_array)
            .ok_or("IPC request needs call or show")?;
        let fields = fields
            .iter()
            .map(|s| {
                s.as_str()
                    .map(str::to_owned)
                    .ok_or("IPC arguments must be strings")
            })
            .collect::<Result<Vec<_>, _>>()?;
        if fields.len() < 2 {
            return Err("IPC call needs a target and function".into());
        }
        let mut fields = fields.into_iter();
        Ok(Self::Call {
            target: fields.next().unwrap(),
            function: fields.next().unwrap(),
            arguments: fields.collect(),
        })
    }
}

fn string(value: &Json, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("IPC reply needs {key}"))
}

pub enum Incoming {
    Legacy(io::Result<Request>),
    Agent(Result<agent_wire::Request, ReadError>),
}

// Sample input: {"call":["flea","path"]} or {"jsonrpc":"2.0","method":"agent.ping"}, newline-terminated.
pub fn read_incoming(input: &mut impl BufRead) -> Incoming {
    let mut bytes = Vec::new();
    let mut frame = read_frame(input, &mut bytes, REQUEST_LIMIT);
    let (mut parsed, legacy, mut agent) = parse_incoming(&bytes);
    // A legacy operation keeps its original cap. Other objects can still declare JSON-RPC later.
    if frame
        .as_ref()
        .is_err_and(|error| error.kind() == io::ErrorKind::InvalidData)
    {
        let object = bytes
            .iter()
            .find(|&&byte| !matches!(byte, b' ' | b'\t' | b'\r'));
        if agent || (!legacy && object.is_none_or(|&byte| byte == b'{')) {
            frame = read_frame(input, &mut bytes, agent_wire::MAX_AGENT_REQ_BYTES);
            (parsed, _, agent) = parse_incoming(&bytes);
        }
    }
    if agent {
        let result = match frame {
            Err(error) => Err(agent_frame_error(
                error,
                !bytes.is_empty(),
                "Request line is too long",
            )),
            Ok(()) => agent_wire::validate_text(&bytes)
                .and(parsed.map_err(|_| agent_wire::Fault::parse()))
                .and_then(agent_wire::Request::from_json)
                .map_err(ReadError::Protocol),
        };
        Incoming::Agent(result)
    } else if bytes.len() > REQUEST_LIMIT {
        Incoming::Legacy(Err(line_too_long()))
    } else {
        Incoming::Legacy(
            frame
                .map_err(|error| match error.kind() {
                    io::ErrorKind::UnexpectedEof => io::ErrorKind::UnexpectedEof.into(),
                    _ => error,
                })
                .and_then(|()| {
                    std::str::from_utf8(&bytes)
                        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
                })
                .and(parsed.map_err(invalid_data))
                .and_then(|value| Request::from_json(value).map_err(invalid_data)),
        )
    }
}

// Sample input: b"{\"jsonrpc\":\"2.0\",", which retains the marker despite the truncated object.
fn parse_incoming(bytes: &[u8]) -> (Result<Json, String>, bool, bool) {
    let mut legacy = false;
    let mut agent = false;
    let value = jsondoc::parse_with_root_keys(bytes, |key| {
        legacy |= matches!(key, "call" | "show");
        agent |= matches!(key, "jsonrpc" | "method");
    });
    (value, legacy, agent)
}

fn invalid_data(error: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

pub fn read_line(input: &mut impl BufRead, limit: usize) -> io::Result<String> {
    let mut bytes = Vec::new();
    read_frame(input, &mut bytes, limit)?;
    String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn write_line(output: &mut impl Write, line: &str) -> io::Result<()> {
    output.write_all(line.as_bytes())?;
    output.flush()
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
