use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const FLEA_DOCK_ID: &str = "com.thisisgm.flea";
pub const DEFAULT_FILE_MANAGERS: [&str; 2] = ["folio", "org.gnome.Nautilus"];
pub const DOCK_STDOUT_MAX: usize = 64 * 1024;
pub const DOCK_STDERR_CAPTURE_MAX: usize = 16 * 1024;
const SYSTEM_OMARCHY_PATH: &str = "/usr/share/omarchy";
const PROBE_SH: &str = "/bin/sh";
const PROBE_FALLBACK_SCRIPT: &str = "if [ -z \"${OMARCHY_PATH:-}\" ]; then \
if [ -n \"$2\" ] && [ -d \"$2\" ]; then export OMARCHY_PATH=\"$2\"; \
elif [ -n \"$3\" ] && [ -d \"$3\" ]; then export OMARCHY_PATH=\"$3\"; fi; fi; \
exec \"$1\" pinned";

pub fn dock_id(pin: &str) -> &str {
    pin.strip_suffix(".desktop").unwrap_or(pin)
}

pub fn is_default_file_manager(pin: &str) -> bool {
    DEFAULT_FILE_MANAGERS.contains(&dock_id(pin))
}

pub fn default_slot(pins: &[String]) -> Option<usize> {
    pins.iter().position(|pin| is_default_file_manager(pin))
}

pub fn has_pin(pins: &[String], id: &str) -> bool {
    pins.iter().any(|pin| dock_id(pin) == dock_id(id))
}

pub fn pin_count(pins: &[String], id: &str) -> usize {
    let target = dock_id(id);
    pins.iter().filter(|pin| dock_id(pin) == target).count()
}

pub fn pins_match_normalized(live: &[String], expected: &[String]) -> bool {
    live.len() == expected.len()
        && live
            .iter()
            .zip(expected)
            .all(|(a, b)| dock_id(a) == dock_id(b))
}

pub fn parse_pins(bytes: &[u8]) -> Result<Vec<String>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "dock: omarchy-dock pinned returned invalid UTF-8".to_string())?;
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

pub fn resolve_omarchy_path_in<'a>(
    current: Option<&OsStr>,
    candidates: impl IntoIterator<Item = &'a Path>,
) -> Option<PathBuf> {
    if current.is_some_and(|val| !val.is_empty()) {
        return None;
    }
    candidates
        .into_iter()
        .find(|dir| dir.is_dir())
        .map(Path::to_path_buf)
}

fn user_omarchy_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".local/share/omarchy"))
}

fn has_explicit_omarchy_path() -> bool {
    std::env::var_os("OMARCHY_PATH").is_some_and(|val| !val.is_empty())
}

pub fn omarchy_path_fallback() -> Option<PathBuf> {
    let current = std::env::var_os("OMARCHY_PATH");
    if current.as_deref().is_some_and(|val| !val.is_empty()) {
        return None;
    }
    let user_dir = user_omarchy_dir();
    let mut candidates: Vec<&Path> = Vec::with_capacity(2);
    if let Some(ref dir) = user_dir {
        candidates.push(dir.as_path());
    }
    candidates.push(Path::new(SYSTEM_OMARCHY_PATH));
    resolve_omarchy_path_in(current.as_deref(), candidates)
}

pub fn dock_command_with_omarchy(program: &Path, fallback: Option<&Path>) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("LC_ALL", "C.UTF-8").env_remove("LANGUAGE");
    if let Some(dir) = fallback {
        cmd.env("OMARCHY_PATH", dir);
    }
    cmd
}

pub fn dock_command(program: &Path) -> Command {
    let fallback = omarchy_path_fallback();
    dock_command_with_omarchy(program, fallback.as_deref())
}

/// Read-only probe for Settings > About: returns true only when `omarchy-dock` is installed,
/// succeeds within `deadline`, and still pins a default file manager (`folio` or `org.gnome.Nautilus`).
pub fn has_unclaimed_default_pin(deadline: Instant) -> bool {
    has_unclaimed_default_pin_with(Path::new("omarchy-dock"), deadline)
}

fn spawn_probe_in(
    program: &Path,
    shell: &Path,
    explicit_omarchy: bool,
    user_dir: Option<&Path>,
    system_dir: &Path,
) -> Option<std::process::Child> {
    let mut cmd = if explicit_omarchy {
        let mut direct = dock_command_with_omarchy(program, None);
        direct.arg("pinned");
        direct
    } else {
        let mut wrapped = Command::new(shell);
        wrapped
            .env("LC_ALL", "C.UTF-8")
            .env_remove("LANGUAGE")
            .arg("-c")
            .arg(PROBE_FALLBACK_SCRIPT)
            .arg("_")
            .arg(program)
            .arg(user_dir.unwrap_or_else(|| Path::new("")))
            .arg(system_dir);
        wrapped
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.spawn().ok()
}

fn spawn_probe(program: &Path) -> Option<std::process::Child> {
    let explicit = has_explicit_omarchy_path();
    let user_dir = (!explicit).then(user_omarchy_dir).flatten();
    spawn_probe_in(
        program,
        Path::new(PROBE_SH),
        explicit,
        user_dir.as_deref(),
        Path::new(SYSTEM_OMARCHY_PATH),
    )
}

fn finish_probe(child: std::process::Child, deadline: Instant) -> bool {
    let Ok((stdout, status)) =
        crate::child_output::capture(child, deadline, DOCK_STDOUT_MAX, &mut [0; 4096])
    else {
        return false;
    };
    if !status.success() {
        return false;
    }
    parse_pins(&stdout).is_ok_and(|pins| default_slot(&pins).is_some())
}

pub fn has_unclaimed_default_pin_with(program: &Path, deadline: Instant) -> bool {
    if Instant::now() >= deadline {
        return false;
    }
    let Some(child) = spawn_probe(program) else {
        return false;
    };
    finish_probe(child, deadline)
}

#[cfg(test)]
#[path = "omarchydock_probe_tests.rs"]
mod tests;
