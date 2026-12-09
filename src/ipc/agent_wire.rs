//! JSON-RPC 2.0 messages carried as one UTF-8 JSON value per line.
use super::wire;
use crate::jsondoc::{self, Json};
use std::io::{self, BufRead};

pub const MAX_AGENT_REQ_BYTES: usize = 256 * 1024;
pub const MAX_AGENT_REPLY_BYTES: usize = 4 * 1024 * 1024;
pub const VERSION: &str = "2.0";

pub const PARSE_ERROR: i32 = -32700;
pub const INVALID_REQUEST: i32 = -32600;
pub const METHOD_NOT_FOUND: i32 = -32601;
pub const INVALID_PARAMS: i32 = -32602;
pub const INTERNAL_ERROR: i32 = -32603;
pub const OVERLOADED: i32 = -32000;
pub const WINDOW: i32 = -32001;
pub const INPUT: i32 = -32002;
pub const CAPTURE: i32 = -32003;
pub const TIMEOUT: i32 = -32004;
pub const SHUTDOWN: i32 = -32005;
pub const CLOCK: i32 = -32006;
pub const STALE_REVISION: i32 = -32007;
pub const FORBIDDEN: i32 = -32008;
pub const TIER_DISABLED: i32 = -32009;

#[derive(Clone, Debug, PartialEq)]
pub enum Id {
    Null,
    String(String),
    Number(String),
}

impl Id {
    fn json(self) -> Json {
        match self {
            Self::Null => Json::Null,
            Self::String(text) => Json::Str(text),
            Self::Number(number) => Json::Num(number),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Request {
    // None is a notification. An explicit null ID still gets a response.
    pub id: Option<Id>,
    pub method: String,
    pub params: Option<Json>,
}

impl Request {
    pub fn decode(line: &str) -> Result<Self, Fault> {
        if line.len() > MAX_AGENT_REQ_BYTES {
            return Err(Fault::invalid("Request line is too long"));
        }
        Self::decode_bytes(line.as_bytes())
    }

    fn decode_bytes(bytes: &[u8]) -> Result<Self, Fault> {
        let line = validate_text(bytes)?;
        Self::from_json(jsondoc::parse(line).map_err(|_| Fault::parse())?)
    }

    pub(super) fn from_json(value: Json) -> Result<Self, Fault> {
        let invalid = || Fault::invalid("Invalid Request");
        if value.get("jsonrpc").and_then(Json::as_str) != Some(VERSION) {
            return Err(invalid());
        }
        let Json::Obj(fields) = value else {
            return Err(invalid());
        };
        let mut id = None;
        let mut method = None;
        let mut params = None;
        for (key, value) in fields {
            match (key.as_str(), value) {
                ("id", Json::Null) => id = Some(Id::Null),
                ("id", Json::Str(text)) => id = Some(Id::String(text)),
                ("id", Json::Num(number)) => id = Some(Id::Number(number)),
                ("method", Json::Str(text)) => method = Some(text),
                ("id" | "method", _) => return Err(invalid()),
                ("params", value) => params = Some(value),
                _ => {}
            }
        }
        let method = method.ok_or_else(invalid)?;
        if params
            .as_ref()
            .is_some_and(|value| !matches!(value, Json::Arr(_) | Json::Obj(_)))
        {
            return Err(Fault {
                id,
                error: Error::new(INVALID_PARAMS, "Invalid params"),
            });
        }
        Ok(Self { id, method, params })
    }
}

#[derive(Debug, PartialEq)]
pub struct Error {
    pub code: i32,
    pub message: String,
    pub data: Option<Json>,
}

impl Error {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    fn json(self) -> Json {
        let mut fields = vec![
            ("code".into(), Json::Num(self.code.to_string())),
            ("message".into(), Json::Str(self.message)),
        ];
        if let Some(data) = self.data {
            fields.push(("data".into(), data));
        }
        Json::Obj(fields)
    }
}

#[derive(Debug, PartialEq)]
pub struct Fault {
    pub id: Option<Id>,
    pub error: Error,
}

impl Fault {
    pub(super) fn invalid(message: &str) -> Self {
        Self {
            id: Some(Id::Null),
            error: Error::new(INVALID_REQUEST, message),
        }
    }

    pub(super) fn parse() -> Self {
        Self {
            id: Some(Id::Null),
            error: Error::new(PARSE_ERROR, "Parse error"),
        }
    }

    pub fn closes_connection(&self) -> bool {
        matches!(self.error.code, PARSE_ERROR | INVALID_REQUEST)
    }
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub id: Id,
    pub outcome: Result<Json, Error>,
}

impl Response {
    pub fn encode(self) -> String {
        let line = encode_response(self.id.clone(), self.outcome);
        if line.len() <= MAX_AGENT_REPLY_BYTES {
            return line;
        }
        let too_long = || Err(Error::new(INTERNAL_ERROR, "Reply line is too long"));
        let line = encode_response(self.id, too_long());
        if line.len() <= MAX_AGENT_REPLY_BYTES {
            line
        } else {
            encode_response(Id::Null, too_long())
        }
    }
}

fn encode_response(id: Id, outcome: Result<Json, Error>) -> String {
    let payload = match outcome {
        Ok(result) => ("result".into(), result),
        Err(error) => ("error".into(), error.json()),
    };
    let mut line = jsondoc::render_compact(&Json::Obj(vec![
        ("jsonrpc".into(), Json::Str(VERSION.into())),
        ("id".into(), id.json()),
        payload,
    ]));
    line.push('\n');
    line
}

#[derive(Debug)]
pub enum ReadError {
    Closed,
    Io(io::Error),
    Protocol(Fault),
}

pub fn read_request(input: &mut impl BufRead) -> Result<Request, ReadError> {
    let bytes = read(input, MAX_AGENT_REQ_BYTES)?;
    Request::decode_bytes(&bytes).map_err(ReadError::Protocol)
}

pub fn read_reply(input: &mut impl BufRead) -> Result<Json, ReadError> {
    let bytes = read(input, MAX_AGENT_REPLY_BYTES)?;
    let line = validate_text(&bytes).map_err(ReadError::Protocol)?;
    jsondoc::parse(line).map_err(|_| ReadError::Protocol(Fault::parse()))
}

// The document parser also serves older state files that accept raw controls in strings.
pub(super) fn validate_text(bytes: &[u8]) -> Result<&str, Fault> {
    let line = std::str::from_utf8(bytes).map_err(|_| Fault::parse())?;
    let mut quoted = false;
    let mut escaped = false;
    for byte in line.bytes() {
        if quoted && byte < b' ' {
            return Err(Fault::parse());
        }
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        }
    }
    Ok(line)
}

fn read(input: &mut impl BufRead, limit: usize) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    match wire::read_frame(input, &mut bytes, limit) {
        Ok(()) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            if bytes.is_empty() {
                Err(ReadError::Closed)
            } else {
                Err(ReadError::Protocol(Fault::parse()))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            Err(ReadError::Protocol(Fault::invalid("Line is too long")))
        }
        Err(error) => Err(ReadError::Io(error)),
    }
}

#[cfg(test)]
#[path = "agent_wire_tests.rs"]
mod tests;
