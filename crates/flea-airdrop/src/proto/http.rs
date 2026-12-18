//! HTTP/1.1 message framing, strict enough to face anyone in radio range
//! (SEC-7).
//!
//! Heads must end every line with CRLF, header names must be tokens, and
//! obsolete line folding is refused. A message may carry `Content-Length` or
//! `Transfer-Encoding: chunked`, never both and neither more than once. Chunk
//! sizes must be plain hex. Bodies are decoded incrementally by
//! [`BodyDecoder`], so a caller never has to buffer one whole.

use std::fmt;
use std::ops::Range;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Largest head (request or status line and headers), and largest chunked
    /// trailer section.
    pub max_head: usize,
    pub max_headers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_head: 16 << 10,
            max_headers: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    HeadTooLarge,
    TooManyHeaders,
    BodyTooLarge,
    /// The connection ended before the message did.
    Truncated,
    Malformed(&'static str),
}

impl Error {
    /// The status a server answers this error with.
    pub fn status(&self) -> u16 {
        match self {
            Error::HeadTooLarge | Error::TooManyHeaders => 431,
            _ => 400,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::HeadTooLarge => f.write_str("HTTP head too large"),
            Error::TooManyHeaders => f.write_str("too many HTTP headers"),
            Error::BodyTooLarge => f.write_str("HTTP body too large"),
            Error::Truncated => f.write_str("HTTP message truncated"),
            Error::Malformed(what) => write!(f, "malformed HTTP: {what}"),
        }
    }
}

impl std::error::Error for Error {}

/// How a message's body is delimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    Length(u64),
    Chunked,
    /// A response body that runs until the connection closes.
    UntilClose,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Headers(Vec<(String, String)>);

impl Headers {
    /// The value of a header that appears once. `None` if it's absent or
    /// repeated, so a repeated header can't be read two ways.
    pub fn get(&self, name: &str) -> Option<&str> {
        let mut values = self.all(name);
        let first = values.next()?;
        values.next().is_none().then_some(first)
    }

    pub fn count(&self, name: &str) -> usize {
        self.all(name).count()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(n, v)| (n.as_str(), v.as_str()))
    }

    fn all<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHead {
    pub method: String,
    pub target: String,
    pub headers: Headers,
    pub body: BodyKind,
    /// `Expect: 100-continue` (UP-3).
    pub expect_continue: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseHead {
    pub status: u16,
    pub headers: Headers,
    pub body: BodyKind,
}

/// Parses a request head at the start of `buf`. `Ok(None)` means more bytes
/// are needed; `Ok(Some((head, n)))` means the head took the first `n`.
pub fn parse_request(buf: &[u8], limits: &Limits) -> Result<Option<(RequestHead, usize)>, Error> {
    let Some((lines, len)) = split_head(buf, limits)? else {
        return Ok(None);
    };
    let (start, fields) = lines
        .split_first()
        .ok_or(Error::Malformed("empty HTTP head"))?;
    let mut parts = start.split(|&b| b == b' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Error::Malformed("bad request line"));
    };
    if method.is_empty() || !method.iter().all(|&b| is_tchar(b)) {
        return Err(Error::Malformed("bad method"));
    }
    if target.first() != Some(&b'/') || !target.iter().all(|&b| b.is_ascii_graphic()) {
        return Err(Error::Malformed("bad request target"));
    }
    if version != b"HTTP/1.1" {
        return Err(Error::Malformed("not HTTP/1.1"));
    }
    let headers = parse_fields(fields, limits)?;
    let body = body_kind(&headers)?.unwrap_or(BodyKind::Length(0));
    let expect_continue = headers
        .all("expect")
        .any(|v| v.eq_ignore_ascii_case("100-continue"));
    Ok(Some((
        RequestHead {
            method: text(method)?.to_owned(),
            target: text(target)?.to_owned(),
            headers,
            body,
            expect_continue,
        },
        len,
    )))
}

/// Parses a response head, as [`parse_request`] does a request head.
pub fn parse_response(buf: &[u8], limits: &Limits) -> Result<Option<(ResponseHead, usize)>, Error> {
    let Some((lines, len)) = split_head(buf, limits)? else {
        return Ok(None);
    };
    let (start, fields) = lines
        .split_first()
        .ok_or(Error::Malformed("empty HTTP head"))?;
    let rest = start
        .strip_prefix(b"HTTP/1.1 ")
        .ok_or(Error::Malformed("not HTTP/1.1"))?;
    let code = rest.get(..3).ok_or(Error::Malformed("bad status line"))?;
    if !code.iter().all(u8::is_ascii_digit) || !(rest.len() == 3 || rest[3] == b' ') {
        return Err(Error::Malformed("bad status line"));
    }
    let status = text(code)?
        .parse()
        .map_err(|_| Error::Malformed("bad status code"))?;
    if !(100..=599).contains(&status) {
        return Err(Error::Malformed("bad status code"));
    }
    let headers = parse_fields(fields, limits)?;
    let body = if (100..200).contains(&status) || status == 204 || status == 304 {
        BodyKind::Length(0)
    } else {
        body_kind(&headers)?.unwrap_or(BodyKind::UntilClose)
    };
    Ok(Some((
        ResponseHead {
            status,
            headers,
            body,
        },
        len,
    )))
}

/// A head's lines, and how many bytes the head took.
type Lines<'a> = (Vec<&'a [u8]>, usize);

/// Finds the end of a head and splits it into lines, enforcing CRLF.
fn split_head<'a>(buf: &'a [u8], limits: &Limits) -> Result<Option<Lines<'a>>, Error> {
    let window = &buf[..buf.len().min(limits.max_head)];
    let Some(end) = window.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() >= limits.max_head {
            Err(Error::HeadTooLarge)
        } else {
            Ok(None)
        };
    };
    let head = &buf[..end];
    if head.is_empty() {
        return Err(Error::Malformed("empty start line"));
    }
    let lines = split_crlf(head)?;
    Ok(Some((lines, end + 4)))
}

fn split_crlf(text: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let mut lines = Vec::new();
    let mut rest = text;
    loop {
        match rest.iter().position(|&b| b == b'\r' || b == b'\n') {
            None => {
                lines.push(rest);
                return Ok(lines);
            }
            Some(i) if rest[i] == b'\r' && rest.get(i + 1) == Some(&b'\n') => {
                lines.push(&rest[..i]);
                rest = &rest[i + 2..];
            }
            Some(_) => return Err(Error::Malformed("bare CR or LF")),
        }
    }
}

fn parse_fields(lines: &[&[u8]], limits: &Limits) -> Result<Headers, Error> {
    if lines.len() > limits.max_headers {
        return Err(Error::TooManyHeaders);
    }
    let mut headers = Vec::with_capacity(lines.len());
    for line in lines {
        headers.push(parse_field(line)?);
    }
    Ok(Headers(headers))
}

fn parse_field(line: &[u8]) -> Result<(String, String), Error> {
    if line.first().is_some_and(|&b| b == b' ' || b == b'\t') {
        return Err(Error::Malformed("obsolete line folding"));
    }
    let colon = line
        .iter()
        .position(|&b| b == b':')
        .ok_or(Error::Malformed("header without a colon"))?;
    let (name, value) = (&line[..colon], &line[colon + 1..]);
    if name.is_empty() || !name.iter().all(|&b| is_tchar(b)) {
        return Err(Error::Malformed("bad header name"));
    }
    let value = value.trim_ascii();
    if value.iter().any(|&b| b != b'\t' && (b < 0x20 || b == 0x7f)) {
        return Err(Error::Malformed("control character in header value"));
    }
    let value = String::from_utf8(value.to_vec())
        .map_err(|_| Error::Malformed("header value is not UTF-8"))?;
    Ok((text(name)?.to_owned(), value))
}

/// The body framing a message's headers declare, rejecting anything
/// ambiguous (SEC-7).
fn body_kind(headers: &Headers) -> Result<Option<BodyKind>, Error> {
    let lengths = headers.count("content-length");
    let encodings = headers.count("transfer-encoding");
    match (lengths, encodings) {
        (0, 0) => Ok(None),
        (1, 0) => {
            let value = headers
                .get("content-length")
                .ok_or(Error::Malformed("missing Content-Length"))?;
            if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::Malformed("bad Content-Length"));
            }
            Ok(Some(BodyKind::Length(
                value
                    .parse()
                    .map_err(|_| Error::Malformed("bad Content-Length"))?,
            )))
        }
        (0, 1) => {
            if headers
                .get("transfer-encoding")
                .is_some_and(|value| value.eq_ignore_ascii_case("chunked"))
            {
                Ok(Some(BodyKind::Chunked))
            } else {
                Err(Error::Malformed("unsupported Transfer-Encoding"))
            }
        }
        (0, _) => Err(Error::Malformed("repeated Transfer-Encoding")),
        (_, 0) => Err(Error::Malformed("repeated Content-Length")),
        _ => Err(Error::Malformed(
            "both Content-Length and Transfer-Encoding",
        )),
    }
}

fn text(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|_| Error::Malformed("non-UTF-8 HTTP field"))
}

fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "",
    }
}

/// A complete response with a `Content-Length` body.
pub fn response(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

pub const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";

/// A `POST` head. The caller adds the framing header.
pub fn post_head(path: &str, headers: &[(&str, &str)]) -> Vec<u8> {
    let mut out = format!("POST {path} HTTP/1.1\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    out.into_bytes()
}

/// One chunk of a chunked body. An empty `data` is the last chunk.
pub fn chunk(data: &[u8]) -> Vec<u8> {
    let mut out = format!("{:x}\r\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
    out
}

#[cfg(test)]
mod tests;

mod body;
pub use body::{BodyDecoder, Step};
