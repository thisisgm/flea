// The marker files beside the icon record, whether they are inside the home, and the icon set Omarchy draws now.
use super::plan::Applied;
use super::shadow::ReconcileSummary;
use super::store::{icon_err, StatePath};
use super::{ALREADY_INSTALLED, FILE_MODE, OMARCHY_SHIPS, SETS};
use crate::userfile::read_text;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};

pub(super) const OPT_OUT: &str = "default-icons.off";
pub(super) const OPT_OUT_TEXT: &str =
    "# Written by `flea --icons off` or `flea --default off`; `flea --icons` removes it.\n";
// Names every template about to be written, from before the first write until Omarchy has redrawn.
// The next run takes over what an interrupted one wrote and finishes the rest.
pub(super) const PENDING: &str = "default-icons.pending";
pub(super) const PENDING_MARK: &str = "# Written by Flea while it installs its Omarchy icons.";
const DEFAULT_SET: &str = "papercraft";
const SET_NAME_MAX: u64 = 256;

impl StatePath {
    // For the reads made before the icon lock, which have no directory descriptor to go through.
    pub(super) fn unlocked(dir: &Path, name: &str) -> Self {
        let path = dir.join(name);
        Self {
            anchored: path.clone(),
            shown: path,
        }
    }

    // Any entry counts, even one Flea cannot read, so an opt-out made by hand holds too.
    pub(super) fn exists(&self) -> bool {
        self.anchored.symlink_metadata().is_ok()
    }

    pub(super) fn mark(&self, text: &str) -> Result<(), String> {
        let file = File::options()
            .write(true)
            .create_new(true)
            .mode(FILE_MODE)
            .open(&self.anchored);
        match file {
            Ok(mut file) => file
                .write_all(text.as_bytes())
                .map_err(|e| icon_err(&self.shown, "written", &e)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(icon_err(&self.shown, "written", &e)),
        }
    }

    pub(super) fn clear(&self) -> Result<(), String> {
        match fs::remove_file(&self.anchored) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(icon_err(&self.shown, "removed", &e)),
        }
    }
}

// Links and `..` are followed as the kernel would; only the part that does not exist yet is read as text.
pub(super) fn inside_home(home: &Path, state: &Path) -> bool {
    let missing =
        |dir: &Path| matches!(dir.symlink_metadata(), Err(e) if e.kind() == ErrorKind::NotFound);
    let Some(existing) = state.ancestors().find(|dir| !missing(dir)) else {
        return false;
    };
    let climbs = state.strip_prefix(existing).map_or(true, |rest| {
        rest.components().any(|part| part == Component::ParentDir)
    });
    let (home, existing) = (home.canonicalize(), existing.canonicalize());
    state.is_absolute()
        && !climbs
        && home.is_ok_and(|home| existing.is_ok_and(|dir| dir.starts_with(home)))
}

pub(super) fn opted_out(state_dir: &Path) -> bool {
    state_dir.join(OPT_OUT).symlink_metadata().is_ok()
}

// The file omarchy-icons-current reads, whose default is Papercraft until a set is picked.
// Sample input: "arcade\n"
pub(super) fn active_set(name: &Path) -> Option<String> {
    match read_text(name, SET_NAME_MAX) {
        Ok(text) => {
            let set = text.trim_end_matches('\n');
            Some(if set.is_empty() { DEFAULT_SET } else { set }.to_string())
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Some(DEFAULT_SET.to_string()),
        Err(_) => None,
    }
}

pub(super) fn format_claim(
    applied: &Applied,
    recorded: &BTreeMap<String, String>,
    record: &BTreeMap<String, String>,
    custom: usize,
    shadow: ReconcileSummary,
) -> String {
    let (owned, retired) = (record.len(), applied.retired());
    let left = format!("{custom} user template{}", plural(custom));
    let gone = format!(
        "removed {retired} template{} another Flea icon replaces",
        plural(retired)
    );
    if record.is_empty() {
        return match (retired, custom) {
            (0, 0) => OMARCHY_SHIPS.to_string(),
            (0, _) => format!("icons: left alone, {left} already present"),
            _ => format!("icons: {gone}"),
        };
    }
    let mut line = if !applied.changed() && shadow.linked == 0 && record == recorded {
        if shadow.restored > 0 {
            "icons: restored standalone icons".to_string()
        } else {
            ALREADY_INSTALLED.to_string()
        }
    } else {
        let sets: Vec<&str> = SETS
            .into_iter()
            .filter(|set| record.keys().any(|rel| rel.starts_with(&format!("{set}/"))))
            .collect();
        let verb = if applied.written() > 0 {
            "installed"
        } else {
            "synced"
        };
        format!(
            "icons: {verb} {owned} template{} ({})",
            plural(owned),
            sets.join(", ")
        )
    };
    if retired > 0 {
        line.push_str(&format!(", {gone}"));
    }
    if custom > 0 {
        line.push_str(&format!(", left {left} alone"));
    }
    line
}

pub(super) fn format_release_ok(removed: usize, custom: usize, helper_ran: bool) -> String {
    let suffix = if helper_ran {
        ""
    } else {
        " (omarchy-theme-set-icons is not installed)"
    };
    match (removed, custom) {
        (0, 0) => format!("icons: cleared record, templates were already absent{suffix}"),
        (0, c) => format!(
            "icons: left {c} user-modified template{} alone{suffix}",
            plural(c)
        ),
        (r, 0) => format!("icons: removed {r} template{}{suffix}", plural(r)),
        (r, c) => format!(
            "icons: removed {r} template{}, left {c} user-modified template{} alone{suffix}",
            plural(r),
            plural(c)
        ),
    }
}

pub(super) fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}
