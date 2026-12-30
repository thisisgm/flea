//! The open folder's re-list after another program changed it: at once after quiet, rested while changes keep coming.
use super::{fuzzy_jump, input::Key, keymap::Map, model::{Model, Row}, wire::Wire};
use flea::relistpace::Pace;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash as _, Hasher as _},
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

#[path = "relist_input.rs"]
mod input;
pub(super) use input::{buffer_key, replay_keys, Input};

#[derive(Clone, PartialEq, Eq)]
pub(in crate::tui) struct RowIdentity {
    path: PathBuf,
    directory: bool,
    mode: usize,
    size: usize,
    modified: i64,
    link: String,
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::tui) enum ArmTargets {
    Folder(PathBuf),
    Cursor {
        cursor: usize,
        row: RowIdentity,
    },
    Marked {
        path: PathBuf,
        count: usize,
        hash: u64,
        rows: Vec<(usize, RowIdentity)>,
    },
}

fn row_identity_of(model: &Model, row: &Row) -> RowIdentity {
    RowIdentity {
        path: model.row_path(row),
        directory: row.directory,
        mode: row.mode,
        size: row.size,
        modified: row.modified,
        link: row.link.clone(),
    }
}

pub(in crate::tui) fn row_identity(model: &Model) -> Option<RowIdentity> {
    if !model.selected.is_empty() {
        return None;
    }
    let row = model.rows.get(&model.cursor)?;
    let path = model.current_path()?;
    Some(RowIdentity {
        path,
        directory: row.directory,
        mode: row.mode,
        size: row.size,
        modified: row.modified,
        link: row.link.clone(),
    })
}

pub(in crate::tui) fn arm_targets(model: &Model, action: &str) -> Option<ArmTargets> {
    if action == "pasteArm" {
        return Some(ArmTargets::Folder(model.path.clone()));
    }
    if !model.selected.is_empty() {
        let mut hasher = DefaultHasher::new();
        for &idx in &model.selected {
            idx.hash(&mut hasher);
        }
        let rows = if model.selected.len() <= model.rows.len() {
            let mut out = Vec::with_capacity(model.selected.len());
            for &idx in &model.selected {
                if let Some(row) = model.rows.get(&idx) {
                    out.push((idx, row_identity_of(model, row)));
                }
            }
            out
        } else {
            Vec::new()
        };
        return Some(ArmTargets::Marked {
            path: model.path.clone(),
            count: model.selected.len(),
            hash: hasher.finish(),
            rows,
        });
    }
    let row = row_identity(model)?;
    Some(ArmTargets::Cursor {
        cursor: model.cursor,
        row,
    })
}

/// Shared context-aware listing action resolver used by direct dispatch and relist replay.
pub(in crate::tui) fn resolve_listing_action(
    model: &Model,
    key: &Key,
    map: &Map,
    armed: &str,
    jump_standing: bool,
) -> String {
    let action_key = key.for_action();
    let key = action_key.as_ref();
    let line_feed = key.name == "LineFeed";
    let legacy_ctrl_h = key.name == "LegacyCtrlH";
    let legacy_jump = (line_feed && !model.choosing).then(|| Key::named("J", "ctrl"));
    let legacy_return = (line_feed && model.choosing).then(|| Key::named("Return", ""));
    let legacy_hidden = (legacy_ctrl_h && !armed.starts_with("prefix:"))
        .then(|| Key::character('H', "ctrl"))
        .filter(|ctrl_h| !map.action(ctrl_h, &model.preset).is_empty());
    let legacy_backspace =
        (legacy_ctrl_h && legacy_hidden.is_none()).then(|| Key::named("Backspace", ""));
    let key = legacy_jump
        .as_ref()
        .or(legacy_return.as_ref())
        .or(legacy_hidden.as_ref())
        .or(legacy_backspace.as_ref())
        .unwrap_or(key);
    if key.name == "Paste" {
        return String::new();
    }
    if let Some(prefix) = armed.strip_prefix("prefix:") {
        return map.sequence(prefix, key, &model.preset, "listing");
    }
    let mut action = if model.choosing
        && key.mods.is_empty()
        && matches!(key.name.as_str(), "Return" | "Enter")
    {
        "open".into()
    } else {
        fuzzy_jump::cycle_when(model, key, map, armed, jump_standing)
            .unwrap_or_else(|| map.action(key, &model.preset))
    };
    if action.is_empty() && key.text == "F" && matches!(key.mods.as_str(), "" | "shift") {
        action = "convert".into();
    }
    action
}

pub(super) fn editor_kind(action: &str) -> Option<&'static str> {
    match action {
        "filter" => Some("filter"),
        "jumpTo" => Some("jump"),
        "search" | "searchContents" => Some("search"),
        "pathBar" => Some("path"),
        "rename" => Some("rename"),
        "newFolder" => Some("mkdir"),
        "newFile" => Some("newfile"),
        "findPrevious" => Some("findPrevious"),
        _ => None,
    }
}

pub(super) fn is_destructive_action(action: &str) -> bool {
    matches!(
        action,
        "trash"
            | "trashArm"
            | "deletePermanently"
            | "cut"
            | "cutArm"
            | "paste"
            | "pasteArm"
            | "movePaste"
    )
}

pub(super) fn is_movement_or_selection(action: &str) -> bool {
    matches!(
        action,
        "cursorDown"
            | "cursorUp"
            | "extendDown"
            | "extendUp"
            | "pageDown"
            | "pageUp"
            | "halfPageDown"
            | "halfPageUp"
            | "first"
            | "cursorFirst"
            | "cursorFirstArm"
            | "last"
            | "cursorLast"
            | "toggleSelect"
            | "selectNext"
            | "clearSelection"
            | "invertSelection"
            | "selectAll"
    )
}

pub struct Relist {
    pub(super) input: Input,
    pub clock: fn() -> Instant,
    origin: Instant,
    pace: Pace,
    owed: bool,
    // The user's own operation asked while a list was out, so its re-list rests for nothing.
    own: bool,
}

impl Default for Relist {
    fn default() -> Self {
        Self {
            input: Input::default(),
            clock: Instant::now,
            origin: Instant::now(),
            pace: Pace::default(),
            owed: false,
            own: false,
        }
    }
}

impl Relist {
    fn now(&self) -> u64 {
        (self.clock)()
            .saturating_duration_since(self.origin)
            .as_millis() as u64
    }

    fn due(&self) -> u64 {
        if self.own {
            0
        } else {
            self.pace.after(0)
        }
    }

    /// The list that goes out covers every change told so far.
    pub fn sent(&mut self) {
        self.owed = false;
        self.own = false;
    }

    /// The user's own operation wants the list again, and one is out already.
    pub fn again(&mut self) {
        self.owed = true;
        self.own = true;
    }

    /// The list out answered; `same` is false when it opened another folder.
    pub fn landed(&mut self, same: bool) {
        self.pace.landed(self.now());
        if !same {
            self.pace = Pace::default();
            self.sent();
        }
    }
}

impl Model {
    pub fn folder_changed(&mut self, wire: &mut Wire) -> io::Result<()> {
        self.relist.owed = true;
        self.relist_due(wire)
    }

    fn relist_waits(&self) -> bool {
        self.relist.owed
            && self.relist.input.is_empty()
            && self.pending.is_none()
            && !self.choose_pending
            && self.search.is_empty()
            && self.prompts.trash.is_none()
    }

    /// Pays the re-list owed once its rest is over.
    pub fn relist_due(&mut self, wire: &mut Wire) -> io::Result<()> {
        let now = self.relist.now();
        if !self.relist_waits() || now < self.relist.due() {
            return Ok(());
        }
        self.restore_cursor = Some(self.cursor);
        if self.menu_action != "deleteRestore" {
            self.restore_path = self.current_path();
        }
        let own = self.relist.own;
        self.open(self.path.clone(), wire)?;
        if !own {
            self.relist.pace.asked(now);
        }
        Ok(())
    }

    pub fn relist_deadline(&self) -> Option<Instant> {
        self.relist_waits()
            .then(|| self.relist.origin + Duration::from_millis(self.relist.due()))
    }
}

#[cfg(test)]
#[path = "relist_tests.rs"]
mod tests;
