use crate::error::io_message;
use flea::omarchydock::{
    dock_command_for_run, parse_pins, spawn_dock_command, DOCK_STDERR_CAPTURE_MAX, DOCK_STDOUT_MAX,
};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::Instant;

pub(super) const DOCK_STDERR_FORWARD_MAX: usize = 4 * 1024;

// Sample: "folio\nGame Vibes\n"
pub(super) fn read_pins(
    program: &Path,
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<String>>, String> {
    let Some(bytes) = run_before(program, "pinned", &[], deadline, stderr_rem)? else {
        return Ok(None);
    };
    parse_pins(&bytes).map(Some)
}

pub(super) fn checked_pins(
    program: &Path,
    action: &str,
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Vec<String>, String> {
    read_pins(program, deadline, stderr_rem)?
        .ok_or_else(|| format!("dock: could not verify {action}, omarchy-dock is not installed"))
}

pub(super) fn write_pins(
    program: &Path,
    pins: &[String],
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<(), String> {
    let args: Vec<&str> = pins.iter().map(String::as_str).collect();
    run_before(program, "pinned", &args, deadline, stderr_rem)?
        .map(|_| ())
        .ok_or_else(|| "dock: could not update pins, omarchy-dock is not installed".to_string())
}

pub(super) fn spawn_run(
    program: &Path,
    verb: &str,
    pins: &[&str],
) -> io::Result<Option<(std::process::Child, Option<String>)>> {
    let (cmd, miss_token) = dock_command_for_run(program, verb, pins);
    spawn_dock_command(program, verb, pins, cmd, miss_token)
}

pub(super) fn run_before(
    program: &Path,
    verb: &str,
    pins: &[&str],
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    run_spawned_before(verb, deadline, stderr_rem, || {
        spawn_run(program, verb, pins)
    })
}

pub(super) fn run_spawned_before(
    verb: &str,
    deadline: Instant,
    stderr_rem: &mut usize,
    spawn: impl FnOnce() -> io::Result<Option<(std::process::Child, Option<String>)>>,
) -> Result<Option<Vec<u8>>, String> {
    if Instant::now() >= deadline {
        return Err(format!("dock: omarchy-dock {verb} timed out"));
    }
    let Some((child, miss_token)) = spawn().map_err(|e| {
        format!(
            "dock: omarchy-dock {verb} could not run: {}",
            io_message(&e)
        )
    })?
    else {
        return Ok(None);
    };
    finish_run_before(child, miss_token, verb, deadline, stderr_rem)
}

pub(super) fn finish_run_before(
    child: std::process::Child,
    miss_token: Option<String>,
    verb: &str,
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    let output = match flea::child_output::capture_output(
        child,
        deadline,
        [DOCK_STDOUT_MAX, DOCK_STDERR_CAPTURE_MAX],
    ) {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::TimedOut => {
            return Err(format!("dock: omarchy-dock {verb} timed out"));
        }
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            return Err(format!("dock: omarchy-dock {verb} output exceeded limit"));
        }
        Err(e) => {
            return Err(format!(
                "dock: omarchy-dock {verb} could not finish: {}",
                io_message(&e)
            ));
        }
    };
    if let Some(expected_miss) = miss_token.as_deref()
        && output.status.code() == Some(127)
        && output.stderr.is_empty()
        && output.stdout == expected_miss.as_bytes()
    {
        return Ok(None);
    }
    super::super::mime::forward_stderr_bounded(&output.stderr, stderr_rem, &mut std::io::stderr());
    if !output.status.success() {
        return Err(format!(
            "dock: omarchy-dock {verb} could not finish ({})",
            output.status
        ));
    }
    Ok(Some(output.stdout))
}
