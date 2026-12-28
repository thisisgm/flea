//! A pane's backend child; all process and pipe work stays off the UI thread.
use crate::pane::requests::RowAction;
use async_channel::Receiver;
use flea::protocol::{FolderFacts, Reply};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc::Sender,
    Arc, Mutex, PoisonError,
};
#[cfg(test)]
use std::thread;
use std::time::{Duration, Instant};
pub(crate) mod plugin_route;
mod start;
mod transport;
pub use transport::list_line;

pub mod status;
pub(crate) mod transfers;
#[cfg(unix)]
mod worker;
#[cfg(not(unix))]
#[path = "platform/windows/backend_worker.rs"]
mod worker;
mod writes;

#[derive(Clone, Debug)]
pub struct Failure {
    pub key: &'static str,
    pub detail: String,
}

#[derive(Debug)]
pub enum Event {
    Filesystem(status::Filesystem),
    /// Optional fsinfo safety facts travel beside the existing size and footer projections.
    FilesystemSystem {
        system: bool,
        reply: Box<Event>,
    },
    /// One wire reply belongs to both the footer and the folder-size planner.
    FilesystemDetails {
        facts: status::Filesystem,
        class: String,
    },
    Plugins(String),
    Path(crate::path::Answer),
    Reply(Reply),
    FolderListed {
        reply: Reply,
        folder: FolderFacts,
    },
    /// The answer to a numbered listing request, which only the pane's newest request may take.
    Numbered {
        request: usize,
        event: Box<Event>,
    },
    Session {
        generation: usize,
        reply: Reply,
    },
    ContentsRefresh {
        generation: usize,
        reply: Reply,
        count: usize,
    },
    Refused {
        operation: String,
        path: String,
        message: String,
        mode: u32,
    },
    /// Supplemental Undo progress, carried alongside the usual refusal through request routing.
    UndoRefused {
        refusal: Box<Event>,
        progress: flea::protocol::UndoProgress,
    },
    Failed(Failure),
    /// One invalid reply line; the session continues, but a listing in flight fails as v0.3.12's parse refusal.
    Garbled(Failure),
    Drained,
    Changed {
        path: String,
    },
    /// A reload's listed line named the rows it changed; the listed reply follows it.
    ReloadChanged(usize),
    Located(Located),
    Paths(Vec<String>),
    Operations(String),
    ListDetails(crate::list::sizes::Reply),
    Peeked(flea::jsondoc::Json),
    TrashLine(String),
    Producer(String),
}

impl Event {
    fn numbered(self, request: Option<usize>) -> Self {
        match request {
            Some(request) => Self::Numbered {
                request,
                event: Box::new(self),
            },
            None => self,
        }
    }
}

// Both locate forms: the single path with its index, and the batch with its id and matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub directory: String,
    pub path: String,
    pub index: i64,
    pub id: Option<u64>,
    pub transfer: i64,
    pub ok: bool,
    pub matches: Vec<(String, usize)>,
}

// A quit barrier carries the deadline past which the child is killed; a closed stdin never kills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Closing {
    Open,
    Quit(Instant),
    Stdin,
    AbortStartup,
}

enum Control {
    List {
        path: String,
        select: Option<String>,
        first: usize,
    },
    Window {
        start: usize,
        count: usize,
    },
    Rows {
        command: &'static str,
        action: RowAction,
    },
    Line(String),
    Quit,
}

pub struct Backend {
    plugin_route: std::sync::OnceLock<plugin_route::Route>,
    plugin_output: async_channel::Sender<Event>,
    formats_requests: AtomicUsize,
    requests: Sender<Control>,
    closing: Arc<Mutex<Closing>>,
    #[cfg(unix)]
    wake: UnixStream,
    #[cfg(not(unix))]
    wake: (),
    pub replies: Receiver<Event>,
    drained: Receiver<()>,
    #[cfg(test)]
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    /// Backend.qml thumbRequests: every thumb line this backend was sent.
    thumbs: std::sync::atomic::AtomicUsize,
    /// Each recently listed folder's "w", which Backend.qml keeps as dirWritable.
    folders: Arc<Mutex<Writable>>,
    transfers: Arc<Mutex<transfers::Transfers>>,
}

/// The "w" of the last folders a backend listed, so a listing of another folder never answers for this one.
#[derive(Default)]
pub(crate) struct Writable(Vec<(String, bool)>);

impl Writable {
    // A pane shows one folder; the rest only cover a swap or a stale session answer landing after it.
    const KEPT: usize = 16;

    pub(crate) fn record(&mut self, folder: String, writable: bool) {
        self.0.retain(|(path, _)| *path != folder);
        if self.0.len() == Self::KEPT {
            self.0.remove(0);
        }
        self.0.push((folder, writable));
    }

    /// A folder no kept listed line names reads writable, Backend.qml's default.
    pub(crate) fn of(&self, folder: &str) -> bool {
        self.known(folder).unwrap_or(true)
    }

    fn known(&self, folder: &str) -> Option<bool> {
        self.0
            .iter()
            .find(|(path, _)| path == folder)
            .map(|(_, writable)| *writable)
    }
}

fn command() -> Command {
    let mut command = Command::new(crate::window::startup::binary());
    command.arg("--backend");
    command
}

fn failure(key: &'static str, detail: impl ToString) -> Failure {
    Failure {
        key,
        detail: detail.to_string(),
    }
}

impl Backend {
    /// Operations use the same ordered backend pipe and shutdown contract.
    pub fn operation(&self, line: String) -> Result<(), Failure> {
        self.line(line)
    }
    /// How many thumb lines this backend accepted, as Backend.qml counts them.
    pub fn thumb_requests(&self) -> usize {
        self.thumbs.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn formats_requests(&self) -> usize {
        self.formats_requests.load(Ordering::Relaxed)
    }
    /// A Columns-owned request, already encoded by its peek producer.
    pub(crate) fn columns_line(&self, line: String) -> Result<(), Failure> {
        self.send(Control::Line(line))
    }
    /// Only the path producer writes these bounded completion requests.
    pub fn path_line(&self, line: String) -> Result<(), Failure> {
        self.send(Control::Line(line))
    }
    pub fn start(path: String, select: Option<String>, first: usize) -> io::Result<Self> {
        Self::start_command(command(), path, select, first)
    }

    // Sample input: {"c":"plugins","op":"enable","id":4,"plugin":"mtorvik.checksums"}
    pub fn plugins(&self, line: String) -> Result<(), Failure> {
        let document = flea::jsondoc::parse(&line).map_err(|_| failure("pane.row_request", ""))?;
        if document.get("c").and_then(flea::jsondoc::Json::as_str) != Some("plugins") {
            return Err(failure("pane.row_request", ""));
        }
        self.send(Control::Line(line))
    }

    pub fn window(&self, start: usize, count: usize) -> Result<(), Failure> {
        self.send(Control::Window { start, count })
    }

    /// Trash owns these serialized requests; the existing pipe worker owns their lifetime and I/O.
    pub fn trash_line(&self, line: String) -> Result<(), Failure> {
        let document = flea::jsondoc::parse(&line).map_err(|_| failure("pane.row_request", ""))?;
        if line.contains(['\n', '\r'])
            || !matches!(
                document.get("c").and_then(flea::jsondoc::Json::as_str),
                Some("trashbrowse" | "trashthumb" | "trashthumbcancel")
            )
        {
            return Err(failure("pane.row_request", ""));
        }
        self.send(Control::Line(line))
    }

    pub fn quiesce(&self) -> Result<(), Failure> {
        self.send(Control::Line("{\"c\":\"thumbcancel\",\"rows\":[]}".into()))?;
        self.send(Control::Line("{\"c\":\"dirsizecancel\"}".into()))
    }

    pub fn list(&self, path: String, select: Option<String>, first: usize) -> Result<(), Failure> {
        self.send(Control::List {
            path,
            select,
            first,
        })
    }

    pub fn rows(&self, command: &'static str, action: RowAction) -> Result<(), Failure> {
        if !matches!(
            command,
            "paths" | "trash" | "dirsize" | "diritems" | "diritems_hidden" | "dirsizecancel"
        ) || action.listing == 0
            || action.rows.is_empty()
        {
            return Err(failure("pane.row_request", ""));
        }
        self.send(Control::Rows { command, action })
    }

    pub fn command(&self, command: &crate::navigation::Command) -> Result<(), Failure> {
        if let crate::navigation::Command::Paths(action) = command {
            return self.rows("paths", action.clone());
        }
        match transport::command_line(command) {
            Some(line) => self.send(Control::Line(line)),
            None => Ok(()),
        }
    }

    pub(crate) fn list_details(&self, line: &'static str) -> Result<(), Failure> {
        self.send(Control::Line(line.into()))
    }

    fn send(&self, control: Control) -> Result<(), Failure> {
        self.place(control).map(drop)
    }

    /// True when a plugin place took the line instead of the backend.
    fn place(&self, control: Control) -> Result<bool, Failure> {
        let closing = self.closing.lock().unwrap_or_else(PoisonError::into_inner);
        if *closing != Closing::Open {
            return Err(failure("window.backend_stopped", ""));
        }
        if let Some(route) = self.plugin_route.get()
            && route.intercept(&control)?
        {
            return Ok(true);
        }
        let thumb = matches!(&control, Control::Line(line) if line.starts_with(r#"{"c":"thumb","#));
        self.requests
            .send(control)
            .map_err(|_| failure("window.backend_stopped", ""))?;
        if thumb {
            self.thumbs
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        drop(closing);
        self.notify();
        Ok(false)
    }

    pub fn drained(&self) -> Receiver<()> {
        self.drained.clone()
    }

    pub fn quit(&self) {
        let mut closing = self.closing.lock().unwrap_or_else(PoisonError::into_inner);
        if *closing == Closing::Open {
            *closing = Closing::Quit(Instant::now() + Duration::from_secs(30));
            drop(closing);
            self.notify();
        }
    }

    // Platform quit: the worker closes stdin and reaps without a deadline, so the child's EOF cleanup runs to its end.
    pub fn close_stdin(&self) {
        *self.closing.lock().unwrap_or_else(PoisonError::into_inner) = Closing::Stdin;
        self.notify();
    }

    /// Lets go of a listing no pane adopted. Its worker kills and reaps the child, so a spawn or a wait the kernel holds never holds the window's thread.
    pub(crate) fn abort_startup(&self) {
        *self.closing.lock().unwrap_or_else(PoisonError::into_inner) = Closing::AbortStartup;
        self.replies.close();
        self.notify();
    }

    fn notify(&self) {
        #[cfg(unix)]
        let _ = (&self.wake).write(&[1]);
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.quit();
        // Release the pipe worker if the detached reader left a full reply queue.
        self.replies.close();
    }
}

#[cfg(test)]
#[path = "backend/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "backend/test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "backend/native31_fixture.rs"]
mod native31_fixture;
