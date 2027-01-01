use crate::backend::regfile::open_if_regular_with_meta;
use crate::claims::shown_path;
use crate::error::io_message;
use crate::userfile::replace_file;
use flea::omarchydock::{dock_id, is_default_file_manager};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::Path;

pub(super) const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const PENDING_COPIN: &str = "pending-copin";
pub(super) const RECORD: &str = "default-dock.txt";
const RECORD_MAX: u64 = 1024;
const RECORD_MODE: u32 = 0o644;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DockRecord {
    Confirmed(String),
    PendingCoPin {
        replaced: String,
        previous: Option<String>,
        expected_hash: String,
    },
}

pub(super) enum Reconciled<'a> {
    Confirmed(&'a str),
    Fallback(Option<&'a str>),
}

pub(super) fn pins_digest(pins: &[String]) -> String {
    let mut hasher = Sha256::new();
    for pin in pins {
        hasher.update(dock_id(pin).as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn reconcile_record<'a>(record: &'a DockRecord, pins: &[String]) -> Reconciled<'a> {
    match record {
        DockRecord::Confirmed(id) => Reconciled::Confirmed(id.as_str()),
        DockRecord::PendingCoPin {
            replaced,
            previous,
            expected_hash,
        } => {
            if pins_digest(pins) == *expected_hash {
                Reconciled::Confirmed(replaced.as_str())
            } else {
                Reconciled::Fallback(previous.as_deref())
            }
        }
    }
}

// Sample: "# Written by `flea --default`; `flea --default off` removes it.\nfolio\n"
pub(super) fn read_record(path: &Path) -> Result<Option<DockRecord>, String> {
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
        return Err(format!(
            "dock: {} could not be read: larger than {RECORD_MAX} bytes",
            shown_path(path)
        ));
    }
    let invalid = || {
        format!(
            "dock: {} does not contain a valid replaced file manager ID",
            shown_path(path)
        )
    };
    let mut lines = text.split_terminator('\n');
    if lines.next() != Some(MARK) {
        return Err(format!(
            "dock: {} was not written by flea --default",
            shown_path(path)
        ));
    }
    let Some(id) = lines.next().filter(|id| is_default_file_manager(id)) else {
        return Err(invalid());
    };
    match (lines.next(), lines.next()) {
        (None, _) => Ok(Some(DockRecord::Confirmed(id.to_string()))),
        (Some(line), None) => match line.strip_prefix("pending-copin ") {
            Some(rest) => {
                let mut parts = rest.split(' ');
                let Some(hash) = parts.next().filter(|h| is_sha256_hex(h)) else {
                    return Err(invalid());
                };
                let previous = match (parts.next(), parts.next()) {
                    (None, _) => None,
                    (Some(prev), None) if is_default_file_manager(prev) => Some(prev.to_string()),
                    _ => return Err(invalid()),
                };
                Ok(Some(DockRecord::PendingCoPin {
                    replaced: id.to_string(),
                    previous,
                    expected_hash: hash.to_string(),
                }))
            }
            None => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

fn format_record(record: &DockRecord) -> String {
    match record {
        DockRecord::Confirmed(id) => format!("{MARK}\n{id}\n"),
        DockRecord::PendingCoPin {
            replaced,
            previous: None,
            expected_hash,
        } => format!("{MARK}\n{replaced}\n{PENDING_COPIN} {expected_hash}\n"),
        DockRecord::PendingCoPin {
            replaced,
            previous: Some(prev),
            expected_hash,
        } => format!("{MARK}\n{replaced}\n{PENDING_COPIN} {expected_hash} {prev}\n"),
    }
}

pub(super) fn store_record(
    path: &Path,
    next: &DockRecord,
    previous: Option<&DockRecord>,
) -> Result<(), String> {
    if previous == Some(next) {
        return Ok(());
    }
    let text = format_record(next);
    match previous {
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

pub(super) fn remove_record(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| path_error(path, "removed", &e))
}

pub(super) fn path_error(path: &Path, action: &str, error: &io::Error) -> String {
    format!(
        "dock: {} could not be {action}: {}",
        shown_path(path),
        io_message(error)
    )
}
