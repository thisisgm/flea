//! The receiver's per-connection state machine (section 8.2).
//!
//! Feed it the bytes TLS decrypted with [`Connection::receive`], the user's
//! answer with [`Connection::accept`] or [`Connection::decline`], and timer
//! expiries with [`Connection::timeout`]; drain what it wants done with
//! [`Connection::poll`]. It never touches the network or the filesystem: an
//! upload comes out as directories and files to create, which the caller
//! writes into a staging directory.
//!
//! Policy is the caller's: this machine prompts for every `/Ask` and never
//! accepts on its own (ASK-3). It serves Everyone mode only.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use super::archive::compress::Compressor;
use super::archive::extract::{self, Allowed, RelPath, Rules};
use super::archive::{self, Unpacked, Unpacker};
use super::http::{self, BodyDecoder, RequestHead};
use super::messages::{
    AskRequest, AskResponse, DiscoverRequest, DiscoverResponse, Offer, STATUS_EVERYONE,
};
use super::plist;

/// ASK-2: how long a prompt holds `/Ask` open.
pub const ASK_TIMEOUT: Duration = Duration::from_secs(15);

/// How long to keep reading a body that's still arriving after its archive
/// completed, before closing (UP-11).
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct Limits {
    pub http: http::Limits,
    pub plist: plist::Limits,
    /// Largest `/Upload` body, compressed.
    pub max_upload_body: u64,
    pub extract: extract::Limits,
    /// Largest DVZip chunk (DVZ-3).
    pub max_dvzip_chunk: u32,
    /// Most bytes buffered while a prompt is up, before the connection is
    /// dropped.
    pub max_buffered: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            http: http::Limits::default(),
            plist: plist::Limits::default(),
            max_upload_body: 16 << 30,
            extract: extract::Limits::default(),
            max_dvzip_chunk: 4 << 20,
            max_buffered: 1 << 20,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub computer_name: String,
    pub model_name: String,
    /// `ReceiverMediaCapabilities`, UTF-8 JSON (DISC-3). Leaving out codecs
    /// gets legacy formats, such as JPEG for HEIC.
    pub media_capabilities: Vec<u8>,
    pub ask_timeout: Duration,
    pub contacts_only: bool,
    pub receiver_record: Option<Vec<u8>>,
    pub limits: Limits,
}

impl Config {
    pub fn new(computer_name: impl Into<String>) -> Self {
        Config {
            computer_name: computer_name.into(),
            model_name: "Linux".into(),
            media_capabilities: br#"{"Version":1}"#.to_vec(),
            ask_timeout: ASK_TIMEOUT,
            contacts_only: false,
            receiver_record: None,
            limits: Limits::default(),
        }
    }
}

/// What the connection needs done, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Write these bytes to the peer.
    Transmit(Vec<u8>),
    /// Call [`Connection::timeout`] after this long, replacing any earlier
    /// timer. `None` cancels it.
    SetTimer(Option<Duration>),
    /// A sender saw this receiver.
    Discovered(DiscoverRequest),
    VerifyContact(Option<Vec<u8>>),
    /// Ask the user. Answer with [`Connection::accept`] or
    /// [`Connection::decline`]. Every field in it is the sender's, to be
    /// escaped before display (SEC-4).
    Ask(AskRequest),
    /// The sender went away while the prompt was up.
    AskWithdrawn,
    /// An accepted URL share. Offer them; don't open them unasked (SEC-4).
    Urls(Vec<String>),
    /// An accepted upload began: create a fresh staging directory.
    UploadStarted,
    /// Create a directory in staging. Parents may not have entries of their
    /// own; create them too.
    CreateDir(RelPath),
    /// Create a file in staging, without replacing anything. `Data` and
    /// then `EndFile` follow.
    CreateFile(RelPath),
    Data(Vec<u8>),
    EndFile,
    /// Everything is in staging. Move it into place, then call
    /// [`Connection::finish_upload`].
    UploadComplete,
    /// The upload failed: delete staging.
    UploadFailed(String),
    /// Close the connection, after transmitting what came before.
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Accept,
    Decline,
}

#[derive(Debug)]
enum State {
    Head,
    Body {
        route: Route,
        decoder: BodyDecoder,
        body: Vec<u8>,
    },
    Prompting(AskRequest),
    CheckingDiscover(DiscoverRequest),
    CheckingAsk(AskRequest),
    Upload(Box<Upload>),
    /// Waiting for the caller to move the upload into place.
    Finishing {
        body: Option<BodyDecoder>,
    },
    /// The response is out; reading what's left of the body before closing.
    Draining(BodyDecoder),
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Discover,
    Ask,
}

#[derive(Debug)]
struct Upload {
    decoder: BodyDecoder,
    unpacker: Unpacker,
    /// Decoded body bytes not yet taken by the unpacker.
    pending: Vec<u8>,
    pending_pos: usize,
}

/// HTTP-7: which requests this connection has had.
#[derive(Debug, Default)]
struct Slots {
    discover: bool,
    /// The `/Ask` that was accepted.
    ask: Option<AskRequest>,
    /// Whether an `/Ask` has been made, accepted or not.
    asked: bool,
    upload: bool,
}

/// One TLS connection's worth of receiver.
#[derive(Debug)]
pub struct Connection {
    config: Arc<Config>,
    input: Vec<u8>,
    eof: bool,
    state: State,
    slots: Slots,
    events: VecDeque<Event>,
}

impl Connection {
    pub fn new(config: Arc<Config>) -> Self {
        Connection {
            config,
            input: Vec::new(),
            eof: false,
            state: State::Head,
            slots: Slots::default(),
            events: VecDeque::new(),
        }
    }

    pub fn is_closed(&self) -> bool {
        matches!(self.state, State::Closed) && self.events.is_empty()
    }

    /// Bytes from the peer.
    pub fn receive(&mut self, data: &[u8]) {
        if !matches!(self.state, State::Closed) {
            self.input.extend_from_slice(data);
        }
    }

    /// The peer closed its side.
    pub fn receive_eof(&mut self) {
        self.eof = true;
    }

    /// The user's answer to the [`Event::Ask`].
    pub fn answer(&mut self, answer: Answer) {
        let State::Prompting(ask) = std::mem::replace(&mut self.state, State::Head) else {
            return;
        };
        self.events.push_back(Event::SetTimer(None));
        match answer {
            Answer::Accept => {
                let body = plist::to_bytes(
                    &AskResponse {
                        receiver_computer_name: self.config.computer_name.clone(),
                        receiver_model_name: self.config.model_name.clone(),
                    }
                    .to_plist(),
                );
                self.transmit(http::response(
                    200,
                    &[("Content-Type", "application/octet-stream")],
                    &body,
                ));
                if let Offer::Urls(urls) = &ask.offer {
                    self.events.push_back(Event::Urls(urls.clone()));
                }
                self.slots.ask = Some(ask);
            }
            // ASK-2: answer a decline rather than leave the sender waiting.
            // Deliberately without the `WWW-Authenticate` RFC 9110 asks a
            // 401 to carry: this isn't an authentication challenge, and
            // senders only read the status (ASK-1).
            Answer::Decline => self.fail(401),
        }
    }

    pub fn accept(&mut self) {
        self.answer(Answer::Accept);
    }

    pub fn decline(&mut self) {
        self.answer(Answer::Decline);
    }

    /// The timer from the last [`Event::SetTimer`] fired.
    pub fn timeout(&mut self) {
        match self.state {
            State::Prompting(_) => self.decline(),
            State::Draining(_) => self.close(),
            _ => {}
        }
    }

    /// The result of moving a completed upload into place.
    pub fn finish_upload(&mut self, result: Result<(), String>) {
        let State::Finishing { body } = std::mem::replace(&mut self.state, State::Head) else {
            return;
        };
        match result {
            Ok(()) => {
                // UP-5.
                self.transmit(http::response(200, &[("Connection", "close")], b""));
                match body {
                    Some(decoder) if !self.eof => {
                        self.events.push_back(Event::SetTimer(Some(DRAIN_TIMEOUT)));
                        self.state = State::Draining(decoder);
                    }
                    _ => self.close(),
                }
            }
            Err(_) => self.fail(500),
        }
    }

    /// The next thing to do, if any.
    pub fn poll(&mut self) -> Option<Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                return Some(event);
            }
            if !self.step() {
                return None;
            }
        }
    }

    fn transmit(&mut self, bytes: Vec<u8>) {
        self.events.push_back(Event::Transmit(bytes));
    }

    fn close(&mut self) {
        if !matches!(self.state, State::Closed) {
            self.state = State::Closed;
            self.input = Vec::new();
            self.events.push_back(Event::Close);
        }
    }

    /// Answers with an error status and closes (SEC-8).
    fn fail(&mut self, status: u16) {
        self.transmit(http::response(status, &[("Connection", "close")], b""));
        self.close();
    }
}

#[derive(Debug)]
enum UploadError {
    Http(http::Error),
    Archive(archive::Error),
}

impl fmt::Display for UploadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UploadError::Http(e) => e.fmt(f),
            UploadError::Archive(e) => e.fmt(f),
        }
    }
}

#[cfg(test)]
mod tests;

mod request;
mod upload;
