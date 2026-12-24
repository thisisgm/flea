//! Hyprland's event socket, which runs one pass at start and one per config reload or own window opening.
use super::run::{warn_once, Sources, Tagger};
use super::{opens, retags};
use crate::compositor::valid_signature;
use flea::ipc::connect::with_timeout;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

// The process's one tagger, so the window can ask it for a pass when its glass inputs change.
static TAGGER: OnceLock<Tagger> = OnceLock::new();

// Hyprland names its event socket this way inside its instance directory.
const SOCKET_NAME: &str = ".socket2.sock";
const CONTROL_NAME: &str = ".socket.sock";
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Hyprland's event socket, placed under XDG_RUNTIME_DIR, or under /tmp when that is unset.
pub(crate) fn socket2_path(runtime: Option<&OsStr>, signature: &OsStr) -> PathBuf {
    let base = runtime
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    base.join("hypr").join(signature).join(SOCKET_NAME)
}

/// Validated event socket path; rejects empty or path-traversal signatures.
pub(crate) fn event_socket(runtime: Option<&OsStr>, signature: Option<&OsStr>) -> Option<PathBuf> {
    let signature = signature.filter(|value| valid_signature(value))?;
    Some(socket2_path(runtime, signature))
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
pub fn start(inputs: crate::window::glass::Inputs) {
    if !omarchy_present_for(
        std::env::var_os("HOME").as_deref(),
        std::env::var_os("XDG_STATE_HOME").as_deref(),
    ) {
        return;
    }
    // Only an owner-only runtime directory is trusted, so another user's socket never answers for the compositor.
    let Ok(runtime) = flea::ipc::endpoint::runtime() else {
        return;
    };
    let Some(socket) = event_socket(
        Some(runtime.as_os_str()),
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").as_deref(),
    ) else {
        return;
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
    tagger.seed(inputs);
    let _ = std::thread::Builder::new()
        .name("flea-glass-events".into())
        .spawn(move || listen(&tagger, &socket));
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

// The first pass covers a window already open; after that each config reload or own window opening asks again.
fn listen(tagger: &Tagger, socket: &Path) {
    let stream = match with_timeout(socket, CONNECT_TIMEOUT) {
        Ok(stream) => stream,
        Err(error) => {
            warn_once(&format!(
                "no Hyprland event socket at {}: {error}",
                socket.display()
            ));
            // The launch still gets its one pass, as it did before the events were needed for it.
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
pub(crate) fn read_events(reader: impl BufRead, socket: &Path, mut retag: impl FnMut(bool)) {
    for line in reader.split(b'\n') {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                eprintln!(
                    "flea-gui: window transparency tag stopped: reading {}: {error}",
                    socket.display()
                );
                return;
            }
        };
        let line = String::from_utf8_lossy(&line);
        if retags(&line) {
            retag(opens(&line));
        }
    }
}
