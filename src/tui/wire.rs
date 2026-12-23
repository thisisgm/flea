use crate::jsondoc::{self, Json};
use flea::backend_lines::Lines;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};

#[derive(Debug, PartialEq)]
pub enum ReplyError {
    Oversized(String),
    Fatal(String),
}

pub struct Wire {
    child: Child,
    pub listing: Option<usize>,
    input: ChildStdin,
    pub events: Receiver<Result<Json, ReplyError>>,
    // One byte per backend event, so the main loop wakes for it instead of waiting out its input timeout.
    wake: Option<UnixStream>,
}
// Sample prefetch: dest ".../gvfs-1-2-3.list", path "/run/user/1000/gvfs/...", start_ms 1728000000000.
pub(crate) fn backend_command(
    exe: &std::path::Path,
    prefetch: Option<&crate::gvfsprefetch::Prefetch>,
) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg("--backend");
    if let Some(found) = prefetch {
        cmd.env(crate::gvfsprefetch::PREFETCH_ENV, &found.dest);
        cmd.env(
            crate::gvfsprefetch::PATH_ENV,
            flea::bytename::exact(&found.path),
        );
        cmd.env(crate::gvfsprefetch::START_ENV, found.start_ms.to_string());
    }
    cmd
}
impl Wire {
    pub fn start(prefetch: Option<&crate::gvfsprefetch::Prefetch>) -> io::Result<Self> {
        Self::spawn(backend_command(&std::env::current_exe()?, prefetch))
    }
    pub(super) fn spawn(mut command: Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| super::words::error("tui.wire.backend_stdin_unavailable"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| super::words::error("tui.wire.backend_stdout_unavailable"))?;
        let (tx, events) = mpsc::channel();
        let (wake, ring) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        // A full socket already holds a wake the loop has not read, so a refused byte loses nothing.
        ring.set_nonblocking(true)?;
        std::thread::spawn(move || {
            let mut send = |result| {
                if tx.send(result).is_err() {
                    return false;
                }
                let _ = (&ring).write(&[1]);
                true
            };
            read_replies(output, &mut send);
            send(Err(ReplyError::Fatal(
                super::words::Text::Key("tui.wire.the_file_list_stopped_restart_flea").to_string(),
            )));
        });
        Ok(Self {
            listing: None,
            child,
            input,
            events,
            wake: Some(wake),
        })
    }
    // -1 once the wake is gone, which poll(2) skips.
    pub fn wake_fd(&self) -> RawFd {
        self.wake.as_ref().map_or(-1, |wake| wake.as_raw_fd())
    }
    // Empties the wake socket and drops it once the reader has closed its end, because a closed socket polls ready forever.
    pub fn drain_wake(&mut self) {
        let mut bytes = [0; 64];
        let closed = match &self.wake {
            Some(wake) => {
                let mut wake: &UnixStream = wake;
                loop {
                    match wake.read(&mut bytes) {
                        Ok(0) => break true,
                        Ok(_) => continue,
                        Err(_) => break false,
                    }
                }
            }
            None => false,
        };
        if closed {
            self.wake = None;
        }
    }
    pub fn send(&mut self, mut fields: Vec<(&str, Json)>) -> io::Result<()> {
        let command = fields
            .iter()
            .find(|(key, _)| *key == "c")
            .and_then(|(_, value)| value.as_str())
            .unwrap_or("");
        if matches!(
            command,
            "trash"
                | "transfer"
                | "paths"
                | "menuaction"
                | "collisions"
                | "mergecollisions"
                | "link"
                | "settags"
        ) && !fields.iter().any(|(key, _)| *key == "listing")
            && let Some(listing) = self.listing {
                fields.push(("listing", number(listing)));
            }
        let document = Json::Obj(fields.into_iter().map(|(k, v)| (k.into(), v)).collect());
        let text = jsondoc::render(&document).replace('\n', "");
        writeln!(self.input, "{}", text)?;
        self.input.flush()
    }
}

fn read_replies(mut output: impl Read, mut send: impl FnMut(Result<Json, ReplyError>) -> bool) {
    let mut lines = Lines::default();
    let mut chunk = [0; 16 * 1024];
    loop {
        let count = match output.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                send(Err(ReplyError::Fatal(error.to_string())));
                break;
            }
        };
        let mut connected = true;
        lines.push(&chunk[..count], count == 0, |line| {
            if connected {
                let result = match line {
                    Some(bytes) => std::str::from_utf8(bytes)
                        .map_err(|error| error.to_string())
                        .and_then(jsondoc::parse)
                        .map_err(ReplyError::Fatal),
                    None => Err(ReplyError::Oversized(
                        "backend reply exceeded line limit".to_owned(),
                    )),
                };
                connected = send(result);
            }
        });
        if count == 0 || !connected {
            break;
        }
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        let _ = self.send(vec![("c", word("quit"))]);
        // A requested shutdown must not orphan a backend; its own quit drains operation workers.
        let _ = self.child.wait();
    }
}
pub fn word(value: &str) -> Json {
    Json::Str(value.into())
}
pub fn number(value: usize) -> Json {
    Json::Num(value.to_string())
}
pub fn text<'a>(value: &'a Json, key: &str) -> &'a str {
    value.get(key).and_then(Json::as_str).unwrap_or("")
}
pub fn count(value: &Json, key: &str) -> usize {
    value
        .get(key)
        .and_then(Json::as_f64)
        .unwrap_or(0.0)
        .max(0.0) as usize
}
pub fn flag(value: &Json, key: &str) -> bool {
    value.get(key).and_then(Json::as_bool).unwrap_or(false)
}

// An echo child for model tests: every send comes back as an event, quit ends it.
#[cfg(test)]
pub(crate) fn echo_wire() -> (Wire, std::thread::JoinHandle<()>) {
    let quit = jsondoc::render(&Json::Obj(vec![("c".into(), word("quit"))])).replace('\n', "");
    let mut child = Command::new("sh").args(["-c",
        r#"while IFS= read -r line; do [ "$line" = "$1" ] && exit 0; printf '%s\n' "$line"; done"#,
        "flea-tui-wire-test", &quit]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, events) = mpsc::channel();
    let reader = std::thread::spawn(move || read_replies(output, |value| tx.send(value).is_ok()));
    // The tests read events straight from the channel and never poll, so they need no wake.
    (
        Wire {
            child,
            input,
            events,
            wake: None,
            listing: None,
        },
        reader,
    )
}

// Ends an echo wire, proving the child exits cleanly rather than lingering.
#[cfg(test)]
pub(crate) fn finish(mut wire: Wire, reader: std::thread::JoinHandle<()>) {
    wire.send(vec![("c", word("quit"))]).unwrap();
    assert!(
        wire.child.wait().unwrap().success(),
        "TUI test wire child did not exit cleanly"
    );
    reader.join().unwrap();
}

// The sort-anchor battery, kept beside this suite so this file stays a mechanism file.
#[cfg(test)]
#[path = "sort_tests.rs"]
pub(super) mod sort_tests;

// Issue 133's key battery, which drives the same echo wire.
#[cfg(test)]
#[path = "trash_tests.rs"]
mod trash_tests;

// Tabs040's reorder battery, which drives the same echo wire.
#[cfg(test)]
#[path = "tabmove_tests.rs"]
mod tabmove_tests;

// The model's status lines and faults, which also need the echo wire.
#[cfg(test)]
#[path = "words_tests.rs"]
mod words_tests;

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
