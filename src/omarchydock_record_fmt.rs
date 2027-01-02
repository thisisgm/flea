use crate::claims::shown_path;
use flea::omarchydock::{dock_id, is_default_file_manager};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
pub const NO_LEGACY_ICON: &str = "legacy-icon=none";
const PENDING_COPIN: &str = "pending-copin";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DockRecord {
    Confirmed {
        id: String,
        legacy_icon: bool,
    },
    PendingCoPin {
        replaced: String,
        previous: Option<String>,
        expected_hash: String,
    },
}

pub enum Reconciled<'a> {
    Confirmed(&'a str, bool),
    Fallback(Option<&'a str>),
}

impl DockRecord {
    pub fn confirmed(id: String, legacy_icon: bool) -> Self {
        Self::Confirmed { id, legacy_icon }
    }

    pub fn legacy_id(&self) -> Option<&str> {
        match self {
            Self::Confirmed {
                id,
                legacy_icon: true,
            } => Some(id.as_str()),
            _ => None,
        }
    }
}

pub fn pins_digest(pins: &[String]) -> String {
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

pub fn reconcile_record<'a>(record: &'a DockRecord, pins: &[String]) -> Reconciled<'a> {
    match record {
        DockRecord::Confirmed { id, legacy_icon } => {
            Reconciled::Confirmed(id.as_str(), *legacy_icon)
        }
        DockRecord::PendingCoPin {
            replaced,
            previous,
            expected_hash,
        } => {
            if pins_digest(pins) == *expected_hash {
                Reconciled::Confirmed(replaced.as_str(), false)
            } else {
                Reconciled::Fallback(previous.as_deref())
            }
        }
    }
}

pub(super) fn parse_record(path: &Path, text: &str) -> Result<DockRecord, String> {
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
    match (lines.next(), lines.next(), lines.next()) {
        (None, _, _) => Ok(DockRecord::confirmed(id.to_string(), true)),
        (Some(NO_LEGACY_ICON), None, _) => Ok(DockRecord::confirmed(id.to_string(), false)),
        (Some(line), third, None) => match line.strip_prefix("pending-copin ") {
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
                match third {
                    None | Some(NO_LEGACY_ICON) => {}
                    Some(_) => return Err(invalid()),
                }
                Ok(DockRecord::PendingCoPin {
                    replaced: id.to_string(),
                    previous,
                    expected_hash: hash.to_string(),
                })
            }
            None => Err(invalid()),
        },
        _ => Err(invalid()),
    }
}

pub(super) fn format_record(record: &DockRecord) -> String {
    match record {
        DockRecord::Confirmed { id, legacy_icon } => {
            let tail = if *legacy_icon {
                ""
            } else {
                "\nlegacy-icon=none"
            };
            format!("{MARK}\n{id}{tail}\n")
        }
        DockRecord::PendingCoPin {
            replaced,
            previous,
            expected_hash,
        } => {
            let prev = previous
                .as_deref()
                .map_or(String::new(), |p| format!(" {p}"));
            format!("{MARK}\n{replaced}\n{PENDING_COPIN} {expected_hash}{prev}\n{NO_LEGACY_ICON}\n")
        }
    }
}
