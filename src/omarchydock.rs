use crate::error::io_message;
use crate::userfile::state_home;
use flea::omarchydock::{
    default_slot, dock_command_for_run, dock_id, has_pin, is_default_file_manager, parse_pins,
    pin_count, pins_match_normalized, spawn_dock_command, DOCK_STDERR_CAPTURE_MAX, DOCK_STDOUT_MAX,
    FLEA_DOCK_ID,
};
#[cfg(test)]
use record::MARK;
use record::{
    path_error, pins_digest, read_record, reconcile_record, remove_record, store_record,
    DockRecord, Reconciled, RECORD,
};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "omarchydock_record.rs"]
mod record;

const DOCK_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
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

fn no_default_status(pins: &[String]) -> String {
    if has_pin(pins, FLEA_DOCK_ID) {
        ALREADY_PINNED
    } else {
        NO_DEFAULT
    }
    .to_string()
}

fn settle_pending_record(path: &Path, pins: &[String]) -> Result<(), String> {
    let Some(existing) = read_record(path)? else {
        return Ok(());
    };
    if !matches!(existing.record, DockRecord::PendingCoPin { .. }) {
        return Ok(());
    }
    match reconcile_record(&existing.record, pins) {
        Reconciled::Confirmed(id) | Reconciled::Fallback(Some(id)) => {
            store_record(path, &DockRecord::Confirmed(id.to_owned()), Some(&existing))?;
            Ok(())
        }
        Reconciled::Fallback(None) => remove_record(path, &existing.version),
    }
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
    let (dir, _lock) = if default_slot(&pins).is_none() {
        let dir = record_dir()?;
        if !matches!(
            read_record(&dir.join(RECORD))?.map(|loaded| loaded.record),
            Some(DockRecord::PendingCoPin { .. })
        ) {
            return Ok(no_default_status(&pins));
        }
        let lock = match lock_dir_before(&dir, deadline) {
            Ok(lock) => lock,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(no_default_status(&pins)),
            Err(e) => return Err(path_error(&dir, "locked", &e)),
        };
        (dir, lock)
    } else {
        let dir = record_dir()?;
        fs::create_dir_all(&dir).map_err(|e| path_error(&dir, "created", &e))?;
        let lock = lock_dir_before(&dir, deadline).map_err(|e| path_error(&dir, "locked", &e))?;
        (dir, lock)
    };
    // Another flea --default or --default off may have changed the list before we got the lock.
    let Some(pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    let path = dir.join(RECORD);
    let Some(slot) = default_slot(&pins) else {
        settle_pending_record(&path, &pins)?;
        return Ok(no_default_status(&pins));
    };
    let existing = read_record(&path)?;
    let previous_id =
        existing
            .as_ref()
            .and_then(|loaded| match reconcile_record(&loaded.record, &pins) {
                Reconciled::Confirmed(id) | Reconciled::Fallback(Some(id)) => Some(id.to_owned()),
                Reconciled::Fallback(None) => None,
            });
    let had_flea = has_pin(&pins, FLEA_DOCK_ID);
    let replaced = pins[slot].clone();
    let next_pins = replace_default_pins(pins, slot);
    let staged = if had_flea {
        DockRecord::PendingCoPin {
            replaced: replaced.clone(),
            previous: previous_id.clone(),
            expected_hash: pins_digest(&next_pins),
        }
    } else {
        DockRecord::Confirmed(replaced.clone())
    };
    let staged_loaded = store_record(&path, &staged, existing.as_ref())?;
    let write = write_pins(program, &next_pins, deadline, &mut stderr_rem);
    let confirmed = checked_pins(program, "claim", deadline, &mut stderr_rem);
    if let Ok(ref live) = confirmed {
        if pins_match_normalized(live, &next_pins) {
            let final_rec = DockRecord::Confirmed(replaced.clone());
            if staged != final_rec {
                let promote = store_record(&path, &final_rec, Some(&staged_loaded));
                write?;
                promote?;
            } else {
                write?;
            }
            return Ok(format!(
                "dock: {FLEA_DOCK_ID} pinned in place of {replaced}"
            ));
        }
        let error = write.err().unwrap_or_else(|| {
            format!("dock: omarchy-dock did not pin {FLEA_DOCK_ID} in place of {replaced}")
        });
        let keep_undo =
            !had_flea && pin_count(live, FLEA_DOCK_ID) == 1 && !has_pin(live, &replaced);
        if !keep_undo {
            let restore = match previous_id {
                Some(id) => store_record(&path, &DockRecord::Confirmed(id), Some(&staged_loaded))
                    .map(|_| ()),
                None => remove_record(&path, &staged_loaded.version),
            };
            return Err(match restore {
                Ok(()) => error,
                Err(restore_err) => {
                    format!("{error}; could not restore undo record: {restore_err}")
                }
            });
        }
        return Err(error);
    }
    write?;
    confirmed?;
    unreachable!("confirmed is Err")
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
    let Some(loaded) = read_record(&path)? else {
        return Ok(NO_RECORD.to_string());
    };
    let Some(mut pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    let (replaced, active) = match reconcile_record(&loaded.record, &pins) {
        Reconciled::Confirmed(id) | Reconciled::Fallback(Some(id)) => {
            let id = id.to_owned();
            let confirmed = DockRecord::Confirmed(id.clone());
            let active = store_record(&path, &confirmed, Some(&loaded))?;
            (id, active)
        }
        Reconciled::Fallback(None) => {
            remove_record(&path, &loaded.version)?;
            return Ok(NO_RECORD.to_string());
        }
    };
    let Some(slot) = pins.iter().position(|pin| dock_id(pin) == FLEA_DOCK_ID) else {
        remove_record(&path, &active.version)?;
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
    if !pins_match_normalized(&confirmed, &pins) {
        return Err(format!(
            "dock: omarchy-dock did not restore {replaced} in place of {FLEA_DOCK_ID}"
        ));
    }
    remove_record(&path, &active.version)?;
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

fn replace_default_pins(pins: Vec<String>, slot: usize) -> Vec<String> {
    let mut next = Vec::with_capacity(pins.len());
    for (idx, pin) in pins.into_iter().enumerate() {
        if idx == slot {
            next.push(FLEA_DOCK_ID.to_string());
        } else if dock_id(&pin) == FLEA_DOCK_ID || is_default_file_manager(&pin) {
            continue;
        } else {
            next.push(pin);
        }
    }
    next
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
    parse_pins(&bytes).map(Some)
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

fn spawn_run(
    program: &Path,
    verb: &str,
    pins: &[&str],
) -> io::Result<Option<(std::process::Child, Option<String>)>> {
    let (cmd, miss_token) = dock_command_for_run(program, verb, pins);
    spawn_dock_command(program, verb, pins, cmd, miss_token)
}

fn run_before(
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

fn run_spawned_before(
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

fn finish_run_before(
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
    super::mime::forward_stderr_bounded(&output.stderr, stderr_rem, &mut std::io::stderr());
    if !output.status.success() {
        return Err(format!(
            "dock: omarchy-dock {verb} could not finish ({})",
            output.status
        ));
    }
    Ok(Some(output.stdout))
}

#[cfg(test)]
#[path = "omarchydock_deferred_b_tests.rs"]
mod deferred_b_tests;
#[cfg(test)]
#[path = "omarchydock_deferred_tests.rs"]
mod deferred_tests;
#[cfg(test)]
#[path = "omarchydock_run_tests.rs"]
mod run_tests;
#[cfg(test)]
#[path = "omarchydock_swap_tests.rs"]
mod swap_tests;
#[cfg(test)]
#[path = "omarchydock_tests.rs"]
mod tests;
