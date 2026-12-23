//! Hyprland's event socket, which runs one pass at start and one per config reload or own window opening.
use super::retags;
use super::run::{warn_once, Sources, Tagger};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::UnixStream;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

// The process's one tagger, so the window can ask it for a pass when its glass inputs change.
static TAGGER: OnceLock<Tagger> = OnceLock::new();

// Hyprland names its event socket this way inside its instance directory.
const SOCKET_NAME: &str = ".socket2.sock";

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

/// Starts the tagger when this process runs under Hyprland; a headless run has no compositor to ask.
pub fn start(inputs: crate::window::glass::Inputs) {
    let Some(signature) = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE") else {
        return;
    };
    // Only this user's own runtime folder is trusted to hold the compositor's socket.
    let runtime = match flea::ipc::endpoint::runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            warn_once(&format!("no Hyprland event socket: {error}"));
            return;
        }
    };
    let Some(socket) = socket2_path(&runtime, &signature) else {
        warn_once("no Hyprland event socket: HYPRLAND_INSTANCE_SIGNATURE is not a plain name");
        return;
    };
    let tagger = TAGGER
        .get_or_init(|| {
            Tagger::new(
                std::process::id(),
                OsString::from("hyprctl"),
                Sources::from_env(),
            )
        })
        .clone();
    tagger.follow(inputs);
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
    let stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(error) => {
            warn_once(&format!(
                "no Hyprland event socket at {}: {error}",
                socket.display()
            ));
            return;
        }
    };
    tagger.retag();
    read_events(BufReader::new(stream), socket, || tagger.retag());
}

/// Asks for a pass on each line that retags; a title Hyprland passed as raw bytes decodes lossily, and only a read error stops.
pub(crate) fn read_events(mut reader: impl BufRead, socket: &Path, mut retag: impl FnMut()) {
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
        if retags(&String::from_utf8_lossy(&line)) {
            retag();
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
