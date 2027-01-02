use crate::userfile::state_home;
#[cfg(test)]
use flea::omarchydock::spawn_dock_command;
use flea::omarchydock::{
    default_slot, dock_id, has_pin, is_default_file_manager, pin_count, pins_match_normalized,
    FLEA_DOCK_ID,
};
use icon::{
    apply_icon_override, format_claim_status, format_release_status, release_icon_override,
    IconRelease, IconSite,
};
#[cfg(test)]
use record::MARK;
use record::{
    path_error, pins_digest, read_record, reconcile_record, remove_record, store_record,
    DockRecord, Reconciled, RECORD,
};
use run::{checked_pins, read_pins, write_pins, DOCK_STDERR_FORWARD_MAX};
#[cfg(test)]
use run::{finish_run_before, run_before, run_spawned_before, spawn_run};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "omarchydock_icon.rs"]
mod icon;
#[path = "omarchydock_record.rs"]
mod record;
#[path = "omarchydock_run.rs"]
mod run;

const DOCK_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
const SKIPPED: &str = "dock: skipped, omarchy-dock is not installed";
const ALREADY_PINNED: &str = "dock: already pinned";
const NO_DEFAULT: &str = "dock: left alone, no default file manager pin found";
const NO_RECORD: &str = "dock: nothing to undo, no flea --default dock record";

#[allow(dead_code)]
pub(super) fn claim() -> Result<String, String> {
    claim_before(Instant::now() + DOCK_DEFAULT_BUDGET)
}

pub(super) fn claim_before(deadline: Instant) -> Result<String, String> {
    claim_with_site_before(
        Path::new("omarchy-dock"),
        record_dir,
        || IconSite::user().map(Some),
        deadline,
    )
}

#[allow(dead_code)]
pub(super) fn release() -> Result<String, String> {
    release_before(Instant::now() + DOCK_DEFAULT_BUDGET)
}

pub(super) fn release_before(deadline: Instant) -> Result<String, String> {
    let site = IconSite::user().ok();
    release_with_site_before(
        Path::new("omarchy-dock"),
        &record_dir()?,
        site.as_ref(),
        deadline,
    )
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

#[cfg(test)]
fn claim_with_before(
    program: &Path,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
    deadline: Instant,
) -> Result<String, String> {
    claim_with_site_before(program, record_dir, || Ok(None), deadline)
}

fn no_default_status(pins: &[String]) -> String {
    if has_pin(pins, FLEA_DOCK_ID) {
        ALREADY_PINNED
    } else {
        NO_DEFAULT
    }
    .to_string()
}

fn settle_record(path: &Path, pins: &[String]) -> Result<Option<String>, String> {
    let Some(existing) = read_record(path)? else {
        return Ok(None);
    };
    match &existing.record {
        DockRecord::Confirmed(id) => Ok(Some(id.clone())),
        DockRecord::PendingCoPin { .. } => match reconcile_record(&existing.record, pins) {
            Reconciled::Confirmed(id) | Reconciled::Fallback(Some(id)) => {
                let id = id.to_owned();
                store_record(path, &DockRecord::Confirmed(id.clone()), Some(&existing))?;
                Ok(Some(id))
            }
            Reconciled::Fallback(None) => {
                remove_record(path, &existing.version)?;
                Ok(None)
            }
        },
    }
}

fn lock_id(file: &File) -> Option<(u64, u64)> {
    file.metadata().ok().map(|m| (m.dev(), m.ino()))
}

fn finish_claim_icon(
    base: String,
    replaced: &str,
    icon_site: impl FnOnce() -> Result<Option<IconSite>, String>,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<String, String> {
    let Some(site) = icon_site()? else {
        return Ok(base);
    };
    let outcome = apply_icon_override(&site, replaced, deadline, state_lock_id)?;
    Ok(format_claim_status(base, outcome))
}

fn claim_with_site_before(
    program: &Path,
    record_dir: impl FnOnce() -> Result<PathBuf, String>,
    icon_site: impl FnOnce() -> Result<Option<IconSite>, String>,
    deadline: Instant,
) -> Result<String, String> {
    let mut stderr_rem = DOCK_STDERR_FORWARD_MAX;
    let Some(pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return Ok(SKIPPED.to_string());
    };
    let (dir, _lock) = if default_slot(&pins).is_none() {
        let dir = record_dir()?;
        let existing = read_record(&dir.join(RECORD))?.map(|loaded| loaded.record);
        let needs_lock = matches!(existing, Some(DockRecord::PendingCoPin { .. }))
            || (existing.is_some() && has_pin(&pins, FLEA_DOCK_ID));
        if !needs_lock {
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
        let settled = settle_record(&path, &pins)?;
        let status = no_default_status(&pins);
        if has_pin(&pins, FLEA_DOCK_ID)
            && let Some(replaced) = settled
        {
            return finish_claim_icon(status, &replaced, icon_site, deadline, lock_id(&_lock));
        }
        return Ok(status);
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
            let base = format!("dock: {FLEA_DOCK_ID} pinned in place of {replaced}");
            return finish_claim_icon(base, &replaced, icon_site, deadline, lock_id(&_lock));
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

#[cfg(test)]
fn release_with_before(program: &Path, dir: &Path, deadline: Instant) -> Result<String, String> {
    release_with_site_before(program, dir, None, deadline)
}

fn release_icon_outcome(
    site: Option<&IconSite>,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<IconRelease, String> {
    match site {
        Some(site) => release_icon_override(site, deadline, state_lock_id),
        None => Ok(IconRelease::None),
    }
}

fn finish_release_icon(
    base: String,
    site: Option<&IconSite>,
    no_record: bool,
    deadline: Instant,
    state_lock_id: Option<(u64, u64)>,
) -> Result<String, String> {
    let outcome = release_icon_outcome(site, deadline, state_lock_id)?;
    Ok(format_release_status(base, outcome, no_record))
}

fn release_with_site_before(
    program: &Path,
    dir: &Path,
    icon_site: Option<&IconSite>,
    deadline: Instant,
) -> Result<String, String> {
    let mut stderr_rem = DOCK_STDERR_FORWARD_MAX;
    let _lock = match lock_dir_before(dir, deadline) {
        Ok(lock) => lock,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return finish_release_icon(NO_RECORD.to_string(), icon_site, true, deadline, None);
        }
        Err(e) => return Err(path_error(dir, "locked", &e)),
    };
    let state_lock_id = lock_id(&_lock);
    let path = dir.join(RECORD);
    let Some(loaded) = read_record(&path)? else {
        return finish_release_icon(
            NO_RECORD.to_string(),
            icon_site,
            true,
            deadline,
            state_lock_id,
        );
    };
    let Some(mut pins) = read_pins(program, deadline, &mut stderr_rem)? else {
        return finish_release_icon(
            SKIPPED.to_string(),
            icon_site,
            false,
            deadline,
            state_lock_id,
        );
    };
    let (replaced, active) = match reconcile_record(&loaded.record, &pins) {
        Reconciled::Confirmed(id) | Reconciled::Fallback(Some(id)) => {
            let id = id.to_owned();
            let confirmed = DockRecord::Confirmed(id.clone());
            let active = store_record(&path, &confirmed, Some(&loaded))?;
            (id, active)
        }
        Reconciled::Fallback(None) => {
            let outcome = release_icon_outcome(icon_site, deadline, state_lock_id)?;
            remove_record(&path, &loaded.version)?;
            return Ok(format_release_status(NO_RECORD.to_string(), outcome, true));
        }
    };
    let Some(slot) = pins.iter().position(|pin| dock_id(pin) == FLEA_DOCK_ID) else {
        let outcome = release_icon_outcome(icon_site, deadline, state_lock_id)?;
        remove_record(&path, &active.version)?;
        return Ok(format_release_status(
            format!("dock: nothing to undo, {FLEA_DOCK_ID} is no longer pinned"),
            outcome,
            false,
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
    let outcome = release_icon_outcome(icon_site, deadline, state_lock_id)?;
    remove_record(&path, &active.version)?;
    Ok(format_release_status(
        format!("dock: restored {replaced} in place of {FLEA_DOCK_ID}"),
        outcome,
        false,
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

#[cfg(test)]
#[path = "omarchydock_deferred_b_tests.rs"]
mod deferred_b_tests;
#[cfg(test)]
#[path = "omarchydock_deferred_tests.rs"]
mod deferred_tests;
#[cfg(test)]
#[path = "omarchydock_icon_edge_tests.rs"]
mod icon_edge_tests;
#[cfg(test)]
#[path = "omarchydock_icon_tests.rs"]
mod icon_tests;
#[cfg(test)]
#[path = "omarchydock_run_tests.rs"]
mod run_tests;
#[cfg(test)]
#[path = "omarchydock_swap_tests.rs"]
mod swap_tests;
#[cfg(test)]
#[path = "omarchydock_tests.rs"]
mod tests;
