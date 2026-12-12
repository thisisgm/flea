use crate::{bytename, runtime_program};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::net::Ipv6Addr;
use std::os::unix::fs::{symlink, DirBuilderExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

pub const OMARCHY: &str = "omarchy-tailscale-send";
pub const STOCK: &str = "tailscale";
pub const UNAVAILABLE: &str = "neither omarchy-tailscale-send nor tailscale is installed";
pub const GUI_SENDER: &str = "flea-taildrop-send";

pub fn is_gui_sender(program: &str) -> bool {
    Path::new(program).file_name() == Some(OsStr::new(GUI_SENDER))
}

pub fn gui_sender(launcher: &Path) -> io::Result<PathBuf> {
    use crate::ipc::endpoint;

    // Use the GUI's backend launch path so a replaced executable can be opened by its original name.
    let executable = if launcher.as_os_str().as_encoded_bytes().contains(&b'/') {
        let path = std::path::absolute(launcher)?;
        (path.is_file() && runtime_program::can_execute(&path)).then_some(path)
    } else {
        runtime_program::find(launcher.as_os_str())
    };
    let executable = executable.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("Taildrop launcher {} is not executable", launcher.display()),
        )
    })?;
    let runtime = endpoint::runtime()?;
    gui_sender_in(&runtime, &executable).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "Could not prepare the Taildrop launcher in {}: {error}",
                runtime.display()
            ),
        )
    })
}

// The GUI runs a single executable with peer and paths. Each launcher path gets its own alias.
fn gui_sender_in(runtime: &Path, launcher: &Path) -> io::Result<PathBuf> {
    use crate::ipc::endpoint;
    const PRIVATE_DIR_MODE: u32 = 0o700;
    let key = Sha256::digest(launcher.as_os_str().as_encoded_bytes());
    let directory = endpoint::directory(runtime)?.join(format!("taildrop-{key:x}"));
    match fs::DirBuilder::new()
        .mode(PRIVATE_DIR_MODE)
        .create(&directory)
    {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error),
    }
    endpoint::validate_runtime(&directory)?;
    let alias = directory.join(GUI_SENDER);
    match symlink(launcher, &alias) {
        Ok(()) => Ok(alias),
        Err(error)
            if error.kind() == io::ErrorKind::AlreadyExists
                && alias.read_link().as_deref().ok() == Some(launcher) =>
        {
            Ok(alias)
        }
        Err(error) => Err(error),
    }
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
