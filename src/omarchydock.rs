use crate::backend::locale::command;
use crate::error::io_message;
use crate::userfile::{read_text, replace_file, state_home};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const FLEA_DOCK_ID: &str = "com.thisisgm.flea";
const DEFAULT_FILE_MANAGERS: [&str; 2] = ["folio", "org.gnome.Nautilus"];
const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const RECORD: &str = "default-dock.txt";
const SKIPPED: &str = "dock: skipped, omarchy-dock is not installed";
const ALREADY_PINNED: &str = "dock: already pinned";
const NO_DEFAULT: &str = "dock: left alone, no default file manager pin found";
const NO_RECORD: &str = "dock: nothing to undo, no flea --default dock record";

pub(super) fn claim() -> Result<String, String> {
    claim_with(Path::new("omarchy-dock"), record_dir)
}

pub(super) fn release() -> Result<String, String> {
    release_with(Path::new("omarchy-dock"), &record_dir()?)
}

fn record_dir() -> Result<PathBuf, String> {
    Ok(state_home()?.join("flea"))
}

fn claim_with(
    program: &Path,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<String, String> {
    let Some(pins) = read_pins(program)? else {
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
    let _lock = lock_dir(&dir).map_err(|e| path_error(&dir, "locked", &e))?;
    // Another flea --default or --default off may have changed the list before we got the lock.
    let Some(mut pins) = read_pins(program)? else {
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
    write_pins(program, &pins)?;
    let confirmed = checked_pins(program, "claim")?;
    if !has_pin(&confirmed, FLEA_DOCK_ID) {
        return Err(format!("dock: omarchy-dock did not pin {FLEA_DOCK_ID}"));
    }
    if let Err(error) = store_record(&path, &replaced, previous_record.as_deref()) {
        return Err(rollback_claim(program, &confirmed, &replaced, &error));
    }
    Ok(format!(
        "dock: {FLEA_DOCK_ID} pinned in place of {replaced}"
    ))
}

fn release_with(program: &Path, dir: &Path) -> Result<String, String> {
    let _lock = match lock_dir(dir) {
        Ok(lock) => lock,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(NO_RECORD.to_string()),
        Err(e) => return Err(path_error(dir, "locked", &e)),
    };
    let path = dir.join(RECORD);
    let Some(replaced) = read_record(&path)? else {
        return Ok(NO_RECORD.to_string());
    };
    let Some(mut pins) = read_pins(program)? else {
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
    write_pins(program, &pins)?;
    let confirmed = checked_pins(program, "undo")?;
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
fn lock_dir(dir: &Path) -> io::Result<File> {
    let file = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)?;
    file.lock()?;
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

fn read_pins(program: &Path) -> Result<Option<Vec<String>>, String> {
    let Some(bytes) = run(program, "pinned", &[])? else {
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

fn checked_pins(program: &Path, action: &str) -> Result<Vec<String>, String> {
    read_pins(program)?
        .ok_or_else(|| format!("dock: could not verify {action}, omarchy-dock is not installed"))
}

fn write_pins(program: &Path, pins: &[String]) -> Result<(), String> {
    let result = if pins.is_empty() {
        run(program, "unpin", &[FLEA_DOCK_ID])?
    } else {
        let args: Vec<&str> = pins.iter().map(String::as_str).collect();
        run(program, "pinned", &args)?
    };
    result
        .map(|_| ())
        .ok_or_else(|| "dock: could not update pins, omarchy-dock is not installed".to_string())
}

fn run(program: &Path, verb: &str, pins: &[&str]) -> Result<Option<Vec<u8>>, String> {
    let output = command(program)
        .arg(verb)
        .args(pins)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output();
    let output = match output {
        Ok(out) => out,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "dock: omarchy-dock {verb} could not run: {}",
                io_message(&e)
            ))
        }
    };
    if !output.status.success() {
        return Err(format!(
            "dock: omarchy-dock {verb} could not finish ({})",
            output.status
        ));
    }
    Ok(Some(output.stdout))
}

fn read_record(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("dock: {} is not a regular file", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(path_error(path, "read", &e)),
    }
    let text = read_text(path, 1024).map_err(|e| path_error(path, "read", &e))?;
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(MARK) {
        return Err(format!(
            "dock: {} was not written by flea --default",
            path.display()
        ));
    }
    match (lines.next(), lines.next()) {
        (Some(id), None) if DEFAULT_FILE_MANAGERS.contains(&dock_id(id)) => {
            Ok(Some(id.to_string()))
        }
        _ => Err(format!(
            "dock: {} does not contain a valid replaced file manager ID",
            path.display()
        )),
    }
}

fn store_record(path: &Path, id: &str, previous: Option<&str>) -> Result<(), String> {
    let text = format!("{MARK}\n{id}\n");
    match previous {
        Some(previous) if previous == id => Ok(()),
        Some(_) => replace_file(path, &text).map_err(|e| format!("dock: {e}")),
        None => {
            flea::executable_file::copy_new(path, &mut text.as_bytes(), text.len() as u64, 0o644)
                .map(|_| ())
                .map_err(|e| format!("dock: could not save undo record: {e}"))
        }
    }
}

fn remove_record(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| path_error(path, "removed", &e))
}

fn path_error(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "dock: {} could not be {action}: {}",
        path.display(),
        io_message(error)
    )
}

fn rollback_claim(program: &Path, confirmed: &[String], replaced: &str, error: &str) -> String {
    let restored = (|| {
        let mut current = checked_pins(program, "claim")?;
        if current != confirmed {
            return Err("the pin list changed again".to_string());
        }
        if let Some(slot) = current.iter().position(|pin| dock_id(pin) == FLEA_DOCK_ID) {
            current[slot] = replaced.to_string();
        }
        write_pins(program, &current)?;
        let pins = checked_pins(program, "rollback")?;
        if has_pin(&pins, FLEA_DOCK_ID) || !has_pin(&pins, replaced) {
            return Err("omarchy-dock did not restore the original pin".to_string());
        }
        Ok(())
    })();
    match restored {
        Ok(()) => format!("{error}; restored {replaced}"),
        Err(why) => format!("{error}; could not restore {replaced}: {why}"),
    }
}

#[cfg(test)]
#[path = "omarchydock_tests.rs"]
mod tests;
