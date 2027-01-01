use crate::backend::locale::command;
use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::error::io_message;
use crate::userfile::{replace_file, state_home};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

const FLEA_DOCK_ID: &str = "com.thisisgm.flea";
const DEFAULT_FILE_MANAGERS: [&str; 2] = ["folio", "org.gnome.Nautilus"];
const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const RECORD: &str = "default-dock.txt";
const RECORD_MAX: u64 = 1024;
const RECORD_MODE: u32 = 0o644;
const DOCK_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
const DOCK_STDOUT_MAX: usize = 64 * 1024;
const DOCK_STDERR_CAPTURE_MAX: usize = 16 * 1024;
const DOCK_STDERR_FORWARD_MAX: usize = 4 * 1024;
const SKIPPED: &str = "dock: skipped, omarchy-dock is not installed";
const ALREADY_PINNED: &str = "dock: already pinned";
const NO_DEFAULT: &str = "dock: left alone, no default file manager pin found";
const NO_RECORD: &str = "dock: nothing to undo, no flea --default dock record";

#[allow(dead_code)]
pub(super) fn claim() -> Result<String, String> {
    claim_before(Instant::now() + DOCK_DEFAULT_BUDGET)
}

pub(super) fn claim_before(deadline: Instant) -> Result<String, String> {
    claim_with_before(Path::new("omarchy-dock"), record_dir, deadline)
}

#[allow(dead_code)]
pub(super) fn release() -> Result<String, String> {
    release_before(Instant::now() + DOCK_DEFAULT_BUDGET)
}

pub(super) fn release_before(deadline: Instant) -> Result<String, String> {
    release_with_before(Path::new("omarchy-dock"), &record_dir()?, deadline)
}

fn record_dir() -> Result<PathBuf, String> {
    Ok(state_home()?.join("flea"))
}

#[cfg(test)]
fn claim_with(
    program: &Path,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<String, String> {
    claim_with_before(program, record_dir, Instant::now() + DOCK_DEFAULT_BUDGET)
}

fn claim_with_before(
    program: &Path,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
    deadline: Instant,
) -> Result<String, String> {
    let mut stderr_rem = DOCK_STDERR_FORWARD_MAX;
    let Some(pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    if has_pin(&pins, FLEA_DOCK_ID) {
        return Ok(ALREADY_PINNED.to_string());
    }
    if default_slot(&pins).is_none() {
        return Ok(NO_DEFAULT.to_string());
    }

    let dir = record_dir()?;
    fs::create_dir_all(&dir).map_err(|e| path_error(&dir, "created", &e))?;
    let _lock = lock_dir_before(&dir, deadline).map_err(|e| path_error(&dir, "locked", &e))?;
    // Another flea --default or --default off may have changed the list before we got the lock.
    let Some(mut pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    if has_pin(&pins, FLEA_DOCK_ID) {
        return Ok(ALREADY_PINNED.to_string());
    }
    let Some(slot) = default_slot(&pins) else {
        return Ok(NO_DEFAULT.to_string());
    };
    let path = dir.join(RECORD);
    let previous_record = read_record(&path)?;
    let replaced = std::mem::replace(&mut pins[slot], FLEA_DOCK_ID.to_string());
    store_record(&path, &replaced, previous_record.as_deref())?;
    let write = write_pins(program, &pins, deadline, &mut stderr_rem);
    let pinned = checked_pins(program, "claim", deadline, &mut stderr_rem)
        .map(|pins| has_pin(&pins, FLEA_DOCK_ID));
    // Keep undo provenance if the write may have landed, even when the helper reports failure.
    if matches!(pinned, Ok(false)) {
        let restore = match previous_record {
            Some(id) => store_record(&path, &id, Some(&replaced)),
            None => remove_record(&path),
        };
        let error = write
            .err()
            .unwrap_or_else(|| format!("dock: omarchy-dock did not pin {FLEA_DOCK_ID}"));
        return Err(match restore {
            Ok(()) => error,
            Err(restore_err) => format!("{error}; could not restore undo record: {restore_err}"),
        });
    }
    write?;
    pinned?;
    Ok(format!(
        "dock: {FLEA_DOCK_ID} pinned in place of {replaced}"
    ))
}

#[cfg(test)]
fn release_with(program: &Path, dir: &Path) -> Result<String, String> {
    release_with_before(program, dir, Instant::now() + DOCK_DEFAULT_BUDGET)
}

fn release_with_before(program: &Path, dir: &Path, deadline: Instant) -> Result<String, String> {
    let mut stderr_rem = DOCK_STDERR_FORWARD_MAX;
    let _lock = match lock_dir_before(dir, deadline) {
        Ok(lock) => lock,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(NO_RECORD.to_string()),
        Err(e) => return Err(path_error(dir, "locked", &e)),
    };
    let path = dir.join(RECORD);
    let Some(replaced) = read_record(&path)? else {
        return Ok(NO_RECORD.to_string());
    };
    let Some(mut pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    let Some(slot) = pins.iter().position(|pin| dock_id(pin) == FLEA_DOCK_ID) else {
        remove_record(&path)?;
        return Ok(format!(
            "dock: nothing to undo, {FLEA_DOCK_ID} is no longer pinned"
        ));
    };
    if has_pin(&pins, &replaced) {
        pins.remove(slot);
    } else {
        pins[slot] = replaced.clone();
    }
    write_pins(program, &pins, deadline, &mut stderr_rem)?;
    let confirmed = checked_pins(program, "undo", deadline, &mut stderr_rem)?;
    if has_pin(&confirmed, FLEA_DOCK_ID) || !has_pin(&confirmed, &replaced) {
        return Err(format!(
            "dock: omarchy-dock did not restore {replaced} in place of {FLEA_DOCK_ID}"
        ));
    }
    remove_record(&path)?;
    Ok(format!(
        "dock: restored {replaced} in place of {FLEA_DOCK_ID}"
    ))
}

// A directory lock serializes Flea's own updates without a second state file to manage.
fn lock_dir_before(dir: &Path, deadline: Instant) -> io::Result<File> {
    let file = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)?;
    super::lock_file_before(&file, deadline)?;
    Ok(file)
}

fn dock_id(pin: &str) -> &str {
    pin.strip_suffix(".desktop").unwrap_or(pin)
}

fn default_slot(pins: &[String]) -> Option<usize> {
    pins.iter()
        .position(|pin| DEFAULT_FILE_MANAGERS.contains(&dock_id(pin)))
}

fn has_pin(pins: &[String], id: &str) -> bool {
    pins.iter().any(|pin| dock_id(pin) == dock_id(id))
}

// Sample: "folio\nGame Vibes\n"
fn read_pins(
    program: &Path,
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<String>>, String> {
    let Some(bytes) = run_before(program, "pinned", &[], deadline, stderr_rem)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes)
        .map_err(|_| "dock: omarchy-dock pinned returned invalid UTF-8".to_string())?;
    Ok(Some(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    ))
}

fn checked_pins(
    program: &Path,
    action: &str,
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Vec<String>, String> {
    read_pins(program, deadline, stderr_rem)?
        .ok_or_else(|| format!("dock: could not verify {action}, omarchy-dock is not installed"))
}

fn write_pins(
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

fn run_before(
    program: &Path,
    verb: &str,
    pins: &[&str],
    deadline: Instant,
    stderr_rem: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    if Instant::now() >= deadline {
        return Err(format!("dock: omarchy-dock {verb} timed out"));
    }
    let child = match command(program)
        .arg(verb)
        .args(pins)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "dock: omarchy-dock {verb} could not run: {}",
                io_message(&e)
            ))
        }
    };
    let output = match flea::child_output::capture_output(
        child,
        deadline,
        [DOCK_STDOUT_MAX, DOCK_STDERR_CAPTURE_MAX],
    ) {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::TimedOut => {
            return Err(format!("dock: omarchy-dock {verb} timed out"))
        }
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            return Err(format!("dock: omarchy-dock {verb} output exceeded limit"))
        }
        Err(e) => {
            return Err(format!(
                "dock: omarchy-dock {verb} could not finish: {}",
                io_message(&e)
            ))
        }
    };
    super::mime::forward_stderr_bounded(&output.stderr, stderr_rem, &mut std::io::stderr());
    if !output.status.success() {
        return Err(format!(
            "dock: omarchy-dock {verb} could not finish ({})",
            output.status
        ));
    }
    Ok(Some(output.stdout))
}

// Sample: "# Written by `flea --default`; `flea --default off` removes it.\nfolio\n"
fn read_record(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("dock: {} is not a regular file", shown_path(path))),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(path_error(path, "read", &e)),
    }
    let (file, meta) = open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)
        .map_err(|e| path_error(path, "read", &e))?;
    let mut text = String::new();
    if meta.len() > RECORD_MAX
        || file
            .take(RECORD_MAX + 1)
            .read_to_string(&mut text)
            .map_err(|e| path_error(path, "read", &e))? as u64
            > RECORD_MAX
    {
        return Err(format!("dock: {} could not be read: larger than {RECORD_MAX} bytes", shown_path(path)));
    }
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(MARK) {
        return Err(format!(
            "dock: {} was not written by flea --default",
            shown_path(path)
        ));
    }
    match (lines.next(), lines.next()) {
        (Some(id), None) if DEFAULT_FILE_MANAGERS.contains(&dock_id(id)) => {
            Ok(Some(id.to_string()))
        }
        _ => Err(format!(
            "dock: {} does not contain a valid replaced file manager ID",
            shown_path(path)
        )),
    }
}

fn store_record(path: &Path, id: &str, previous: Option<&str>) -> Result<(), String> {
    let text = format!("{MARK}\n{id}\n");
    match previous {
        Some(previous) if previous == id => Ok(()),
        Some(_) => replace_file(path, &text).map_err(|e| format!("dock: {e}")),
        None => flea::executable_file::copy_new(
            path,
            &mut text.as_bytes(),
            text.len() as u64,
            RECORD_MODE,
        )
        .map(|_| ())
        .map_err(|e| format!("dock: could not save undo record: {e}")),
    }
}

fn remove_record(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| path_error(path, "removed", &e))
}

fn path_error(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "dock: {} could not be {action}: {}",
        shown_path(path),
        io_message(error)
    )
}

#[cfg(test)]
#[path = "omarchydock_tests.rs"]
mod tests;
