// Undo's half of the Trash: one entry back to where it came from, or the reason it stays.
use super::{gio, list, Entry};
use crate::backend::homerestore::{restore_from_home, RESTORE_TAKEN};
use crate::backend::opsreq::destdir::{
    is_held, resolve_held_existing, spelled, WalkError, NOT_RETURNED, SYMLINK_REFUSED,
};
use crate::backend::topdirtrash::restore_from_topdir;
use crate::backend::trashdelete::Reviewed;
use crate::error::FleaError;
use crate::paths::percent_decode_bytes;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

pub fn restore(entry: &Entry) -> Result<(), FleaError> {
    if is_held(&entry.original) {
        let mut held = entry.clone();
        if held.uri.is_empty() {
            held.uri = listed(entry)?.uri;
        }
        return restore_held(&held);
    }
    if !entry.uri.is_empty() {
        // A home Trash entry whose own record names this path goes back in-process, so undo spawns no gio for it.
        if let Some(done) = restore_from_home(entry) {
            return done;
        }
        // A topdir Trash entry on a mount gio refuses to name restores in-process the same way, on its own record's proof.
        if let Some(done) = restore_from_topdir(entry) {
            return done.map_err(|msg| err(&msg));
        }
        return restore_uri(entry);
    }
    restore_uri(&listed(entry)?)
}

// The Trash's own entry for a step no list named when it was trashed, or why none is certain to be it.
fn listed(entry: &Entry) -> Result<Entry, FleaError> {
    // A step with no time (a record from before the time was kept) cannot be told from another item of the same path.
    if entry.trashed_at.is_empty() {
        return Err(err(
            "this item was trashed without a Trash entry, so it cannot be restored",
        ));
    }
    // A list that fails says so, never that the item is gone from a Trash nobody could read.
    let Some(after) = list() else {
        return Err(err(
            "the Trash could not be listed, so that item cannot be restored yet",
        ));
    };
    let fresh: Vec<&Entry> = after
        .iter()
        .filter(|e| e.original == *spelled(&entry.original) && !entry.before.contains(&e.uri))
        .collect();
    // Two new entries for one path cannot be told apart, so undo refuses rather than guess.
    if fresh.len() > 1 {
        return Err(err(&format!(
            "that item was trashed at {} but the Trash holds more than one new item from that place, so it cannot be restored",
            shown(&entry.trashed_at)
        )));
    }
    let [one] = fresh.as_slice() else {
        return Err(err(&format!(
            "that item was trashed at {} but is no longer listed, so it cannot be restored",
            shown(&entry.trashed_at)
        )));
    };
    // Only the item trashed at this step's own time is this step's; a later item from the same place is refused.
    if !matches_time(&entry.trashed_at, deletion_date(&one.uri).as_deref()) {
        return Err(err(&format!("that item was trashed at {} but the Trash holds no item from that time, so it cannot be restored", shown(&entry.trashed_at))));
    }
    Ok((*one).clone())
}

// gio looks a name up again in its own process, so for a held folder it only says where the Trash keeps the item, and the
// Trash view's checked claim moves that item back here.
fn restore_held(entry: &Entry) -> Result<(), FleaError> {
    if let Some(done) = restore_from_home(entry) {
        return done;
    }
    if let Some(done) = restore_from_topdir(entry) {
        return done.map_err(|msg| err(&msg));
    }
    let (backing, _at) = backing(&entry.uri).ok_or_else(|| err(NOT_RETURNED))?;
    match resolve_held_existing(&entry.original) {
        Ok(target) if target.path().symlink_metadata().is_ok() => return Err(err(RESTORE_TAKEN)),
        Ok(_) | Err(WalkError::NotFound) => {}
        Err(WalkError::Symlink) => return Err(err(SYMLINK_REFUSED)),
        Err(WalkError::Io(e)) => return Err(crate::error::from_io("undo", "", &e)),
    }
    #[cfg(not(test))]
    let recovery = crate::backend::trashdelete::recovery_root().map_err(|msg| err(&msg))?;
    #[cfg(test)]
    let recovery = _at.with_file_name("recovery");
    backing.restore(&entry.original, &recovery).map_err(|failure| err(&String::from(failure)))
}

// The item a Trash entry keeps, checked against its record, and its path.
// Sample gio line: "  standard::target-uri: file:///mnt/.Trash-1000/files/a%20b.txt".
fn backing(uri: &str) -> Option<(Reviewed, PathBuf)> {
    let wanted = "--attributes=id::file,standard::target-uri";
    let out = gio(&["info", "--nofollow-symlinks", wanted, uri])?;
    let text = String::from_utf8(out.stdout).ok()?;
    let value = |name| {
        text.lines()
            .find_map(|line| line.trim_start().strip_prefix(name))
    };
    let path = percent_decode_bytes(value("standard::target-uri: file://")?);
    let path = PathBuf::from(OsString::from_vec(path));
    let item = Reviewed::inspect(path.clone(), value("id::file: ")?).ok()?;
    Some((item, path))
}

// The app's one date form, YYYY-MM-DD HH:MM, cut from a DeletionDate stamp; a stamp of another shape prints as it is.
fn shown(stamp: &str) -> String {
    match stamp_secs(stamp) {
        Some(_) => format!("{} {}", &stamp[..10], &stamp[11..16]),
        None => stamp.to_string(),
    }
}

// Both stamps keep whole seconds from the same trash event, so a few seconds cover truncation and scheduling.
const DELETION_SKEW_SECS: i64 = 5;
// A chunk's stamp is taken as its gio call begins, and that call ends within TRASH_TIMEOUT plus TRASH_KILL_AFTER.
pub(super) const CHUNK_SECS: i64 = 11;

// A valid journal stamp allows the fallback only when the provider has no deletion date.
fn matches_time(trashed_at: &str, date: Option<&str>) -> bool {
    let Some(was) = stamp_secs(trashed_at) else {
        return false;
    };
    match date {
        None | Some("") => true,
        Some(date) => stamp_secs(date).is_some_and(|now| {
            (-DELETION_SKEW_SECS..=CHUNK_SECS + DELETION_SKEW_SECS).contains(&(now - was))
        }),
    }
}

// The Trash's own deletion date for one listed URI, in DeletionDate form.
fn deletion_date(uri: &str) -> Option<String> {
    let out = gio(&["info", "--attributes=trash::deletion-date", uri])?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("trash::deletion-date: "))
        .map(str::to_string)
}

// The civil-date arithmetic counts days in 400-year eras from 0000-03-01, then shifts to 1970-01-01.
const YEARS_PER_ERA: i64 = 400;
const DAYS_PER_YEAR: i64 = 365;
const DAYS_PER_ERA: i64 = 146097;
// From March, every five months span 153 days, so a month's first day is (153 * month + 2) / 5.
const DAYS_PER_FIVE_MONTHS: i64 = 153;
const EPOCH_SHIFT_DAYS: i64 = 719468;
pub(super) const SECS_PER_DAY: i64 = 86400;
const SECS_PER_HOUR: i64 = 3600;
const SECS_PER_MINUTE: i64 = 60;

// Days since the Unix epoch for a civil date, so a DeletionDate becomes comparable seconds.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let shifted = if month <= 2 { year - 1 } else { year };
    let month_of_year = if month <= 2 { month + 9 } else { month - 3 };
    let era = shifted.div_euclid(YEARS_PER_ERA);
    let year_of_era = shifted - era * YEARS_PER_ERA;
    let day_of_year = (DAYS_PER_FIVE_MONTHS * month_of_year + 2) / 5 + day - 1;
    era * DAYS_PER_ERA
        + (year_of_era * DAYS_PER_YEAR + year_of_era / 4 - year_of_era / 100 + day_of_year)
        - EPOCH_SHIFT_DAYS
}

// Seconds since the epoch for a "YYYY-MM-DDTHH:MM:SS" stamp, in the local time both writers keep.
pub(super) fn stamp_secs(stamp: &str) -> Option<i64> {
    let bytes = stamp.as_bytes();
    if bytes.len() != 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| {
        if !bytes[from..to].iter().all(u8::is_ascii_digit) {
            return None;
        }
        stamp[from..to].parse::<i64>().ok()
    };
    let date = days_from_civil(num(0, 4)?, num(5, 7)?, num(8, 10)?);
    Some(
        date * SECS_PER_DAY
            + num(11, 13)? * SECS_PER_HOUR
            + num(14, 16)? * SECS_PER_MINUTE
            + num(17, 19)?,
    )
}

fn restore_uri(entry: &Entry) -> Result<(), FleaError> {
    match gio(&["trash", "--restore", &entry.uri]) {
        Some(o) if o.status.success() => Ok(()),
        Some(o) => {
            let msg = String::from_utf8_lossy(&o.stderr);
            Err(err(msg
                .lines()
                .last()
                .unwrap_or("the item could not be restored from the Trash")))
        }
        None => Err(err(
            "gio is not installed, so nothing can be restored from the Trash",
        )),
    }
}

pub(crate) fn err(msg: &str) -> FleaError {
    FleaError {
        where_: "undo".to_string(),
        path: String::new(),
        msg: msg.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{stamp_secs, SECS_PER_DAY};

    #[test]
    fn trash_stamp_requires_ascii_digits() {
        for malformed in [
            "2026-01-01T00:00:+5",
            "+026-01-01T00:00:05",
            "2026--1-01T00:00:05",
            "2026-01-01T00:00:\u{ff15}",
        ] {
            assert_eq!(stamp_secs(malformed), None, "{malformed}");
        }
        assert_eq!(stamp_secs("1969-12-31T23:59:59"), Some(-1));
        assert_eq!(stamp_secs("1970-01-01T00:00:00"), Some(0));
        assert_eq!(stamp_secs("1970-01-01T23:59:59"), Some(SECS_PER_DAY - 1));
    }
}

#[cfg(kani)]
#[path = "trashrestore_proofs.rs"]
mod proofs;
