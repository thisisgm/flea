//! One hyprctl question over Hyprland's own control socket, so a tag pass starts no process.
use super::run::HYPRCTL_MAX_BYTES;
use flea::ipc::connect::with_timeout;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::time::{Duration, Instant};

/// The request hyprctl itself would send for these arguments, or None for one Flea never asks this way.
/// Sample input: `["clients", "-j"]` answers `j/clients`.
fn wire_command(args: &[&str]) -> Option<String> {
    match args {
        ["clients", "-j"] => Some("j/clients".to_owned()),
        ["getprop", window, prop] => Some(format!("/getprop {window} {prop}")),
        ["eval", "--", lua] => Some(format!("/eval {lua}")),
        ["dispatch", rest @ ..] if !rest.is_empty() => {
            Some(format!("/dispatch {}", rest.join(" ")))
        }
        _ => None,
    }
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(left)
}

/// Sends one request and reads its whole reply under one deadline; an empty or oversized reply is an error.
pub(super) fn request(
    socket: &Path,
    args: &[&str],
    timeout: Duration,
) -> Option<io::Result<String>> {
    wire_command(args).map(|command| exchange(socket, command.as_bytes(), timeout))
}

fn exchange(socket: &Path, command: &[u8], timeout: Duration) -> io::Result<String> {
    let deadline = Instant::now() + timeout;
    let mut stream = with_timeout(socket, time_left(deadline)?)?;
    stream.set_write_timeout(Some(time_left(deadline)?))?;
    stream.write_all(command)?;
    stream.shutdown(Shutdown::Write)?;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        stream.set_read_timeout(Some(time_left(deadline)?))?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) if reply.len() + read > HYPRCTL_MAX_BYTES => {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(read) => reply.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    if reply.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(String::from_utf8_lossy(&reply).into_owned())
}

/// The compositor took the question and never answered, so asking again through hyprctl would only wait longer.
pub(super) fn stalled(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
