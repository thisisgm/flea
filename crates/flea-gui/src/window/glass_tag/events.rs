//! Hyprland's event socket, which runs one pass at start and one per config reload or own window opening.
use super::run::{warn_once, Sources, Tagger};
use super::{opens, retags, Premap};
use crate::compositor::valid_signature;
use flea::ipc::connect::with_timeout;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

// The process's one tagger, so the window can ask it for a pass when its glass inputs change.
static TAGGER: OnceLock<Tagger> = OnceLock::new();

// Hyprland names its event socket this way inside its instance directory.
const SOCKET_NAME: &str = ".socket2.sock";
const CONTROL_NAME: &str = ".socket.sock";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

// A longer line is judged by its start and the rest of it is skipped; the event and the app's own class come first.
const LINE_BYTES: u64 = 64 * 1024;

/// Hyprland's event socket under the runtime folder; a signature that is anything but one plain name has none.
pub(crate) fn socket2_path(runtime: &Path, signature: &OsStr) -> Option<PathBuf> {
    let mut parts = Path::new(signature).components();
    let plain = matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(name)), None) if name == signature
    );
    plain.then(|| runtime.join("hypr").join(signature).join(SOCKET_NAME))
}

/// Validated event socket path; rejects missing runtime dirs and empty or path-traversal signatures.
pub(crate) fn event_socket(runtime: Option<&OsStr>, signature: Option<&OsStr>) -> Option<PathBuf> {
    let runtime = runtime.filter(|value| !value.is_empty()).map(Path::new)?;
    let signature = signature.filter(|value| valid_signature(value))?;
    socket2_path(runtime, signature)
}

/// True only when an Omarchy state directory exists; vanilla Hyprland sessions keep their own rules.
pub(crate) fn omarchy_present_for(home: Option<&OsStr>, state: Option<&OsStr>) -> bool {
    let home_dir = home
        .filter(|value| !value.is_empty())
        .map(|value| PathBuf::from(value).join(".local/state/omarchy"));
    let state_dir = state
        .filter(|value| !value.is_empty())
        .map(|value| PathBuf::from(value).join("omarchy"));
    home_dir.is_some_and(|dir| dir.is_dir()) || state_dir.is_some_and(|dir| dir.is_dir())
}

/// Starts the tagger when this process runs under Omarchy on Hyprland; headless or non-Omarchy sessions skip it.
pub fn start(inputs: crate::window::glass::Inputs) -> Premap {
    if !omarchy_present_for(
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_STATE_HOME").as_deref(),
    ) {
        return Premap::default();
    }
    let Some(signature) =
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|value| !value.is_empty())
    else {
        return Premap::default();
    };
    // Only this user's own runtime folder is trusted to hold the compositor's socket.
    let runtime = match flea::ipc::endpoint::runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            warn_once(&format!("no Hyprland event socket: {error}"));
            return Premap::default();
        }
    };
    let Some(socket) = event_socket(Some(runtime.as_os_str()), Some(&signature)) else {
        warn_once("no Hyprland event socket: HYPRLAND_INSTANCE_SIGNATURE is not a plain name");
        return Premap::default();
    };
    let tagger = TAGGER
        .get_or_init(|| {
            Tagger::new(
                std::process::id(),
                OsString::from("hyprctl"),
                Sources::from_env(),
            )
            .with_control(socket.with_file_name(CONTROL_NAME))
        })
        .clone();
    // Start the initial rule pass immediately so it does not wait on the event socket connect.
    let premap = tagger.first_pass(inputs);
    let _ = std::thread::Builder::new()
        .name("flea-glass-events".into())
        .spawn(move || listen(&tagger, &socket));
    premap
}

#[cfg(test)]
thread_local! {
    // The inputs this thread's window last handed over, so a test sees the hand-off without Hyprland.
    pub(crate) static HANDED: std::cell::Cell<Option<crate::window::glass::Inputs>> =
        const { std::cell::Cell::new(None) };
}

/// Hands the window's applied glass inputs to the tagger; nothing happens off Hyprland, where none was started.
pub fn follow(inputs: crate::window::glass::Inputs) {
    #[cfg(test)]
    HANDED.with(|handed| handed.set(Some(inputs)));
    if let Some(tagger) = TAGGER.get() {
        tagger.follow(inputs);
    }
}

/// Removes this process's Glassy rule after the application's event loop returns normally.
pub fn stop() {
    if let Some(tagger) = TAGGER.get() {
        tagger.stop();
    }
}

/// Waits at most `timeout` for cleanup so a refused startup never hangs on an unresponsive compositor.
pub fn stop_within(timeout: Duration) -> bool {
    TAGGER
        .get()
        .is_none_or(|tagger| tagger.stop_within(timeout))
}

// Listens for config reloads and own window opens; runs a follow-up pass once connected so
// a window that mapped between start() and socket connect cannot miss tagging.
fn listen(tagger: &Tagger, socket: &Path) {
    let stream = match with_timeout(socket, CONNECT_TIMEOUT) {
        Ok(stream) => stream,
        Err(error) => {
            warn_once(&format!(
                "no Hyprland event socket at {}: {error}",
                socket.display()
            ));
            tagger.retag();
            return;
        }
    };
    tagger.retag();
    read_events(BufReader::new(stream), socket, |opened| {
        if opened {
            tagger.retag_now();
        } else {
            tagger.retag();
        }
    });
}

/// Asks for a pass on each line that retags, saying whether this app's window opened; a title Hyprland passed as raw bytes decodes lossily, and only a read error stops.
pub(crate) fn read_events(mut reader: impl BufRead, socket: &Path, mut retag: impl FnMut(bool)) {
    let mut line = Vec::new();
    loop {
        match next_line(&mut reader, &mut line) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                eprintln!(
                    "flea-gui: window transparency tag stopped: reading {}: {error}",
                    socket.display()
                );
                return;
            }
        }
        let text = String::from_utf8_lossy(&line);
        if retags(&text) {
            retag(opens(&text));
        }
    }
}

// Fills line with the next line's first LINE_BYTES and passes over the rest; false is the end of the socket.
fn next_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<bool> {
    line.clear();
    if reader.take(LINE_BYTES).read_until(b'\n', line)? == 0 {
        return Ok(false);
    }
    if line.pop_if(|byte| *byte == b'\n').is_none() {
        while let rest @ [_, ..] = reader.fill_buf()? {
            let end = rest.iter().position(|byte| *byte == b'\n');
            let passed = end.map_or(rest.len(), |at| at + 1);
            reader.consume(passed);
            if end.is_some() {
                break;
            }
        }
    }
    Ok(true)
}
