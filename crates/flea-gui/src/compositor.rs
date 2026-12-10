//! Hyprland rounding and animations:enabled are read off the UI thread at startup and on config reloads.
use flea::jsondoc::{self, Json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

pub(crate) const CORNER_DEFAULT: f32 = 0.;
// The first wait before a lost or missing socket2 subscription is retried.
const RECONNECT_FIRST: Duration = Duration::from_millis(50);
// The longest wait between subscription retries.
const RECONNECT_CAP: Duration = Duration::from_secs(1);
// Bounded read and write timeout for direct .socket.sock queries so a wedged compositor never stalls startup.
const SOCKET_TIMEOUT: Duration = Duration::from_millis(250);
// Hyprland option replies are small JSON or key-value text; cap reads so a bad peer cannot grow memory.
const MAX_SOCKET_REPLY: u64 = 16 * 1024;

#[derive(Default)]
pub(crate) struct Corner(pub f32);
impl gpui::Global for Corner {}

pub(crate) fn corner(cx: &gpui::App) -> f32 {
    cx.try_global::<Corner>()
        .map_or(CORNER_DEFAULT, |value| value.0)
}

pub(crate) fn valid_corner(value: f64) -> f32 {
    if value.is_finite() && (0. ..=f64::from(f32::MAX)).contains(&value) {
        value as f32
    } else {
        CORNER_DEFAULT
    }
}

// Sample input: "int: 8\nset: true".
fn plain_rounding(answer: &str) -> f32 {
    let mut set = None;
    let mut int = None;
    for line in answer.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("set:") {
            set = rest.trim().parse::<bool>().ok();
        } else if let Some(rest) = trimmed.strip_prefix("int:") {
            int = rest.trim().parse::<f64>().ok();
        }
    }
    if set == Some(false) {
        return CORNER_DEFAULT;
    }
    int.map_or(CORNER_DEFAULT, valid_corner)
}

// Sample input: {"option":"decoration:rounding","int":8,"set":true} or "int: 8\nset: true".
fn rounding(answer: &str) -> f32 {
    if let Ok(value) = jsondoc::parse(answer) {
        return Some(value)
            .filter(|value| value.get("set").and_then(Json::as_bool) != Some(false))
            .and_then(|value| value.get("int").and_then(Json::as_f64))
            .map_or(CORNER_DEFAULT, valid_corner);
    }
    plain_rounding(answer)
}

// Sample input: "bool: false\nset: true".
fn plain_animating(answer: &str) -> bool {
    for line in answer.lines() {
        if let Some(rest) = line.trim().strip_prefix("bool:") {
            return rest.trim() != "false";
        }
    }
    true
}

// Sample input: {"option": "animations:enabled", "bool": false, "set": true }; anything unreadable leaves motion on.
fn animating(answer: &str) -> bool {
    if let Ok(value) = jsondoc::parse(answer) {
        return value.get("bool").and_then(Json::as_bool) != Some(false);
    }
    plain_animating(answer)
}

enum SocketQuery {
    Reply(String),
    Timeout,
    Unavailable,
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

fn option_socket(socket: &Path, name: &str, timeout: Duration) -> SocketQuery {
    let mut stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(_) => return SocketQuery::Unavailable,
    };
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.set_read_timeout(Some(timeout));
    let request = format!("j/getoption {name}");
    if let Err(error) = stream.write_all(request.as_bytes()) {
        return if is_timeout(&error) {
            SocketQuery::Timeout
        } else {
            SocketQuery::Unavailable
        };
    }
    let _ = stream.shutdown(Shutdown::Write);
    let mut bytes = Vec::new();
    match stream.take(MAX_SOCKET_REPLY).read_to_end(&mut bytes) {
        Ok(_) => SocketQuery::Reply(String::from_utf8(bytes).unwrap_or_default()),
        Err(error) if is_timeout(&error) => SocketQuery::Timeout,
        Err(_) => SocketQuery::Unavailable,
    }
}

fn option(command: &Path, name: &str) -> Option<String> {
    Command::new(command)
        .args(["getoption", name, "-j"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What one read of the compositor answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    pub corner: f32,
    /// Hyprland's animations:enabled; Flea's motion switch follows it.
    pub animations: bool,
}

/// The reading a lost or absent compositor leaves: square corners and motion on.
pub(crate) const UNREAD: Reading = Reading {
    corner: CORNER_DEFAULT,
    animations: true,
};

fn query_socket(event_socket: &Path) -> PathBuf {
    event_socket.with_file_name(".socket.sock")
}

fn option_from(
    query: Option<&Path>,
    command: &Path,
    name: &str,
    timeout: Duration,
) -> Option<Option<String>> {
    if let Some(socket) = query {
        match option_socket(socket, name, timeout) {
            SocketQuery::Reply(answer) => return Some(Some(answer)),
            SocketQuery::Timeout => return None,
            SocketQuery::Unavailable => {}
        }
    }
    Some(option(command, name))
}

fn read_at(query: Option<&Path>, command: &Path, timeout: Duration) -> Reading {
    let Some(corner_answer) = option_from(query, command, "decoration:rounding", timeout) else {
        return UNREAD;
    };
    let Some(anim_answer) = option_from(query, command, "animations:enabled", timeout) else {
        return UNREAD;
    };
    Reading {
        corner: corner_answer.map_or(CORNER_DEFAULT, |answer| rounding(&answer)),
        animations: anim_answer.is_none_or(|answer| animating(&answer)),
    }
}

#[cfg(test)]
fn read(command: &Path) -> Reading {
    read_at(None, command, SOCKET_TIMEOUT)
}

// Hyprland's event socket for this session, absent outside one.
pub(crate) fn socket() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .zip(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty()))
        .map(|(runtime, signature)| {
            PathBuf::from(runtime)
                .join("hypr")
                .join(signature)
                .join(".socket2.sock")
        })
}

#[derive(Default)]
struct Control {
    stopped: bool,
    socket: Option<UnixStream>,
}

pub(crate) struct Service(Arc<(Mutex<Control>, Condvar)>);

// Sample input: configreloaded>> followed by a newline; unrelated socket2 events are ignored.
fn reload(line: &[u8]) -> bool {
    line.strip_suffix(b"\n").unwrap_or(line) == b"configreloaded>>"
}

impl Service {
    pub(crate) fn start(
        publish: impl FnMut(Reading) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::at(socket(), PathBuf::from("hyprctl"), publish)
    }

    pub(crate) fn at(
        path: Option<PathBuf>,
        command: PathBuf,
        publish: impl FnMut(Reading) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::at_with_timeout(path, command, SOCKET_TIMEOUT, publish)
    }

    fn at_with_timeout(
        path: Option<PathBuf>,
        command: PathBuf,
        timeout: Duration,
        mut publish: impl FnMut(Reading) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let Some(path) = path else {
            let _ = publish(UNREAD);
            return Ok(Self(Arc::default()));
        };
        let query = query_socket(&path);
        let service = Self(Arc::default());
        let control = service.0.clone();
        std::thread::Builder::new()
            .name("flea-compositor".into())
            .spawn(move || {
                let mut first = true;
                let mut backoff = RECONNECT_FIRST;
                loop {
                    // Subscribe before reading so a reload racing the query is not lost.
                    let stream = UnixStream::connect(&path).ok();
                    {
                        let mut state = control.0.lock().unwrap();
                        if state.stopped {
                            return;
                        }
                        state.socket = stream.as_ref().and_then(|stream| stream.try_clone().ok());
                    }
                    if (first || stream.is_some())
                        && !publish(read_at(Some(&query), &command, timeout))
                    {
                        return;
                    }
                    first = false;
                    if let Some(stream) = stream {
                        backoff = RECONNECT_FIRST;
                        let mut reader = BufReader::new(stream);
                        let mut line = Vec::new();
                        loop {
                            line.clear();
                            match reader.read_until(b'\n', &mut line) {
                                Ok(0) | Err(_) => break,
                                Ok(_) if reload(&line) => {
                                    // A reload still buffered after Drop is never acted on.
                                    if control.0.lock().unwrap().stopped
                                        || !publish(read_at(Some(&query), &command, timeout))
                                    {
                                        return;
                                    }
                                }
                                Ok(_) => {}
                            }
                        }
                        let mut state = control.0.lock().unwrap();
                        state.socket = None;
                        if state.stopped {
                            return;
                        }
                        drop(state);
                        if !publish(UNREAD) {
                            return;
                        }
                    }
                    // Retry the subscription, never poll the rounding option; Drop wakes this wait.
                    let (state, _) = control
                        .1
                        .wait_timeout_while(control.0.lock().unwrap(), backoff, |state| {
                            !state.stopped
                        })
                        .unwrap();
                    if state.stopped {
                        return;
                    }
                    backoff = (backoff * 2).min(RECONNECT_CAP);
                }
            })?;
        Ok(service)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let mut state = self.0 .0.lock().unwrap();
        state.stopped = true;
        if let Some(socket) = state.socket.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        self.0 .1.notify_all();
    }
}

#[cfg(test)]
#[path = "compositor_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "compositor_socket_tests.rs"]
mod socket_tests;
