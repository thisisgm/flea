//! Windows stdio backend worker matching `backend::worker::Worker`.
use super::{failure, transport, Closing, Control, Event, Failure};
use flea::protocol::Request;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{mpsc::Receiver, Arc, Mutex, PoisonError};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PIPE_READ_BUFFER: usize = 64 * 1024;

fn encode_control(bytes: &mut Vec<u8>, control: Control) -> std::io::Result<bool> {
    bytes.clear();
    let mut quit = false;
    match control {
        Control::Quit => {
            quit = true;
            Request::Quit.write_to(bytes)?;
        }
        Control::Line(line) => {
            bytes.extend_from_slice(line.as_bytes());
            if !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
        }
        Control::Rows { command, action } => transport::write_rows(bytes, command, &action)?,
        Control::Window { start, count } => Request::Window { start, count }.write_to(bytes)?,
        Control::List {
            first,
            path,
            select,
        } => Request::List {
            first,
            path: &path,
            select: select.as_deref(),
        }
        .write_to(bytes)?,
    }
    Ok(quit)
}

pub(super) struct Worker<'a> {
    requests: Receiver<Control>,
    _closing: Arc<Mutex<Closing>>,
    folders: Arc<Mutex<super::Writable>>,
    transfers: Arc<Mutex<super::transfers::Transfers>>,
    output: &'a async_channel::Sender<Event>,
}

type SharedState = (
    Arc<Mutex<super::Writable>>,
    Arc<Mutex<super::transfers::Transfers>>,
);

impl<'a> Worker<'a> {
    pub(super) fn new(
        requests: Receiver<Control>,
        _wake: (),
        _closing: Arc<Mutex<Closing>>,
        (folders, transfers): SharedState,
        output: &'a async_channel::Sender<Event>,
    ) -> Self {
        Self {
            requests,
            _closing,
            folders,
            transfers,
            output,
        }
    }

    pub(super) fn run(self, mut command: Command, first_line: String) -> Result<(), Failure> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| failure("window.backend_start", e))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| failure("window.backend_start", "missing stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| failure("window.backend_start", "missing stdout"))?;

        let mut first = first_line.into_bytes();
        if !first.ends_with(b"\n") {
            first.push(b'\n');
        }
        let _ = stdin.write_all(&first);
        let _ = stdin.flush();

        let requests = self.requests;
        let writer = std::thread::Builder::new()
            .name("flea-backend-in".into())
            .spawn(move || {
                let mut buf = Vec::with_capacity(256);
                while let Ok(ctrl) = requests.recv() {
                    let Ok(quit) = encode_control(&mut buf, ctrl) else {
                        break;
                    };
                    if stdin.write_all(&buf).is_err() || stdin.flush().is_err() || quit {
                        break;
                    }
                }
            });

        let mut reader = BufReader::with_capacity(PIPE_READ_BUFFER, stdout);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if !trimmed.is_empty()
                && !dispatch_reply(&self.transfers, &self.folders, self.output, trimmed)
            {
                break;
            }
            line.clear();
        }
        let _ = child.kill();
        let _ = child.wait();
        if let Ok(handle) = writer {
            let _ = handle.join();
        }
        Ok(())
    }
}

fn dispatch_reply(
    transfers: &Mutex<super::transfers::Transfers>,
    folders: &Mutex<super::Writable>,
    output: &async_channel::Sender<Event>,
    trimmed: &str,
) -> bool {
    if transfers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .answered(trimmed)
    {
        return true;
    }
    let parsed = transport::wire_line(trimmed);
    if let Some((folder, writable)) = parsed.listed_folder {
        folders
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(folder, writable);
    }
    if let Some(changed) = parsed.reload_changed {
        let req = match &parsed.event {
            Event::Numbered { request, .. } => Some(*request),
            _ => None,
        };
        let _ = output.send_blocking(Event::ReloadChanged(changed).numbered(req));
    }
    output.send_blocking(parsed.event).is_ok()
}
