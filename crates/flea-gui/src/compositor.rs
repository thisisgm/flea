//! Hyprland rounding and animations:enabled are read off the UI thread at startup and on config reloads.
use flea::ipc::connect::with_timeout;
use flea::jsondoc::{self, Json};
use std::{
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(not(unix))]
use std::net::TcpStream as UnixStream;

pub(crate) const CORNER_DEFAULT: f32 = 0.;
// The first wait before a lost or missing socket2 subscription is retried.
const RECONNECT_FIRST: Duration = Duration::from_millis(50);
// The longest wait between subscription retries.
const RECONNECT_CAP: Duration = Duration::from_secs(1);
// The direct queries share one deadline across connections, writes and reads.
const SOCKET_TIMEOUT: Duration = Duration::from_millis(250);
// Hyprland option replies are small JSON objects.
const MAX_SOCKET_REPLY: usize = 16 * 1024;
const MAX_EVENT_LINE_BYTES: usize = 64 * 1024;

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

// Sample input: {"option":"decoration:rounding","int":8,"set":true}.
fn rounding(answer: &str) -> f32 {
    jsondoc::parse(answer)
        .ok()
        .filter(|value| value.get("set").and_then(Json::as_bool) != Some(false))
        .and_then(|value| value.get("int").and_then(Json::as_f64))
        .map_or(CORNER_DEFAULT, valid_corner)
}

// Sample input: {"option":"animations:enabled","bool":false,"set":true}.
fn animating(answer: &str) -> bool {
    jsondoc::parse(answer)
        .ok()
        .and_then(|value| value.get("bool").and_then(Json::as_bool))
        != Some(false)
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(remaining)
}

fn option_socket(socket: &Path, name: &str, deadline: Instant) -> io::Result<String> {
    let mut stream = with_timeout(socket, time_left(deadline)?)?;
    let request = format!("j/getoption {name}");
    let mut unwritten = request.as_bytes();
    while !unwritten.is_empty() {
        stream.set_write_timeout(Some(time_left(deadline)?))?;
        match stream.write(unwritten) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => unwritten = &unwritten[n..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    stream.shutdown(Shutdown::Write)?;

    let mut reply = Vec::new();
    let mut chunk = [0; 4096];
    while reply.len() < MAX_SOCKET_REPLY {
        stream.set_read_timeout(Some(time_left(deadline)?))?;
        let limit = chunk.len().min(MAX_SOCKET_REPLY - reply.len());
        match stream.read(&mut chunk[..limit]) {
            Ok(0) => break,
            Ok(n) => reply.extend_from_slice(&chunk[..n]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    time_left(deadline)?;
    Ok(String::from_utf8(reply).unwrap_or_default())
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
    deadline: Instant,
) -> Option<Option<String>> {
    if let Some(socket) = query {
        match option_socket(socket, name, deadline) {
            Ok(answer) => return Some(Some(answer)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                return None;
            }
            Err(_) => {}
        }
    }
    Some(option(command, name))
}

fn read_at(query: Option<&Path>, command: &Path, timeout: Duration) -> Option<Reading> {
    let deadline = Instant::now() + timeout;
    let corner_answer = option_from(query, command, "decoration:rounding", deadline)?;
    let anim_answer = option_from(query, command, "animations:enabled", deadline)?;
    Some(Reading {
        corner: corner_answer.map_or(CORNER_DEFAULT, |answer| rounding(&answer)),
        animations: anim_answer.is_none_or(|answer| animating(&answer)),
    })
}

#[cfg(test)]
fn read(command: &Path) -> Reading {
    read_at(None, command, SOCKET_TIMEOUT).unwrap_or(UNREAD)
}

pub(crate) fn valid_signature(signature: &OsStr) -> bool {
    let bytes = flea::bytename::os_bytes(signature);
    !matches!(bytes.as_ref(), b"" | b"." | b"..") && !bytes.contains(&b'/') && !bytes.contains(&0)
}

// Hyprland's event socket for this session, absent outside one.
pub(crate) fn socket() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .zip(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| valid_signature(value)))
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

    /// An absent session publishes defaults without starting a subprocess.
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
                    let stream = with_timeout(&path, timeout).ok();
                    {
                        let mut state = control
                            .0
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if state.stopped {
                            return;
                        }
                        state.socket = stream.as_ref().and_then(|stream| stream.try_clone().ok());
                    }
                    if first || stream.is_some() {
                        let reading =
                            read_at(Some(&query), &command, timeout).or(first.then_some(UNREAD));
                        if reading.is_some_and(|reading| !publish(reading)) {
                            return;
                        }
                    }
                    first = false;
                    if let Some(stream) = stream {
                        backoff = RECONNECT_FIRST;
                        let mut reader = BufReader::new(stream);
                        let mut line = Vec::with_capacity(MAX_EVENT_LINE_BYTES);
                        loop {
                            match read_event(&mut reader, &mut line) {
                                Ok(0) | Err(_) => break,
                                Ok(_) if reload(&line) => {
                                    // A reload still buffered after Drop is never acted on.
                                    if control
                                        .0
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .stopped
                                        || read_at(Some(&query), &command, timeout)
                                            .is_some_and(|reading| !publish(reading))
                                    {
                                        return;
                                    }
                                }
                                Ok(_) => {}
                            }
                        }
                        let mut state = control
                            .0
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
                        .wait_timeout_while(
                            control
                                .0
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner),
                            backoff,
                            |state| !state.stopped,
                        )
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if state.stopped {
                        return;
                    }
                    backoff = (backoff * 2).min(RECONNECT_CAP);
                }
            })?;
        Ok(service)
    }
}

// Sample input: workspace>>2\n is one compositor event.
fn read_event(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<usize> {
    line.clear();
    let count = reader
        .take(MAX_EVENT_LINE_BYTES as u64)
        .read_until(b'\n', line)?;
    if count == MAX_EVENT_LINE_BYTES && !line.ends_with(b"\n") {
        line.clear();
        reader.skip_until(b'\n')?;
    }
    Ok(count)
}

impl Drop for Service {
    fn drop(&mut self) {
        let mut state = self
            .0
             .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
