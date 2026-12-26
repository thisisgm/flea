use crate::{bytename, runtime_program};
use std::ffi::OsStr;
use std::net::Ipv6Addr;
use std::path::Path;
use std::process::Command;
use std::io;

pub const OMARCHY: &str = "omarchy-tailscale-send";
pub const STOCK: &str = "tailscale";
pub const UNAVAILABLE: &str = "neither omarchy-tailscale-send nor tailscale is installed";
pub const GUI_SENDER: &str = "flea-taildrop-send";

// A window opened before an update still starts its sends through this alias of the new executable.
pub fn is_gui_sender(program: &str) -> bool {
    Path::new(program).file_name() == Some(OsStr::new(GUI_SENDER))
}

pub fn command(peer: &str, paths: &[String]) -> io::Result<Command> {
    command_in(peer, paths, std::env::var_os("PATH").as_deref())
}

pub(crate) fn command_in(
    peer: &str,
    paths: &[String],
    path: Option<&OsStr>,
) -> io::Result<Command> {
    if let Some(program) = runtime_program::find_in(OsStr::new(OMARCHY), path) {
        return Ok(omarchy_command(&program, peer, paths));
    }
    let program = runtime_program::find_in(OsStr::new(STOCK), path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, UNAVAILABLE))?;
    let target = stock_target(peer)?;
    let files = bytename::args(paths)
        .map(std::path::absolute)
        .collect::<io::Result<Vec<_>>>()?;
    let mut command = Command::new(program);
    // -- ends flag parsing and absolute file args also keep a literal "-" away from Tailscale's stdin mode.
    command.args(["file", "cp", "--"]).args(files).arg(target);
    Ok(command)
}

pub fn omarchy_command(program: &Path, peer: &str, paths: &[String]) -> Command {
    let mut command = Command::new(program);
    command.arg(peer).args(bytename::args(paths));
    command
}

// Sample input: "phone.tail.ts.net" gives "phone.tail.ts.net:", and "fd7a:115c:a1e0::1" gains brackets and a colon.
fn stock_target(peer: &str) -> io::Result<String> {
    let address = peer
        .strip_prefix('[')
        .and_then(|name| name.strip_suffix(']'))
        .unwrap_or(peer);
    if address.parse::<Ipv6Addr>().is_ok() {
        return Ok(format!("[{address}]:"));
    }
    if peer.is_empty()
        || peer.starts_with('-')
        || !peer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Taildrop peer",
        ));
    }
    Ok(format!("{peer}:"))
}

#[cfg(test)]
#[path = "taildrop_send_tests.rs"]
mod tests;
