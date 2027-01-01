//! The rows and flyouts one row opens, the hidden set's reader, and the rules a row's state follows.
use super::build::{RailEntry, ANY_EXECUTE_BIT, S_IFDIR, S_IFLNK, S_IFMT, S_IFREG};
use super::entry::{Entry, Text};

#[path = "rows_flyouts.rs"]
mod flyouts;

pub use flyouts::{
    class_on, code_icons_label, compress_entries, copy_as_entries, ext_thumbs_entry, extract_entry,
    extract_hint, flyout_entries, flyout_leaves, header_entries, hidden_row, image_kind,
    is_disk_image, lone_choice, paste_as_entries, sort_entries, submenu_for, submenu_glyph, Lone,
    Submenu, OPEN_WITH_OTHER, SORT_DEFAULT, SORT_ORDERS,
};

pub fn canonical_hidden_id(id: &str) -> &str {
    match id {
        "rclone" => "sendRclone",
        _ => id,
    }
}

// Open is never in the stored set, so a hand-edited state file cannot empty a menu.
pub fn is_hidden(hidden: &[String], action: &str) -> bool {
    if action == "open" {
        return false;
    }
    hidden
        .iter()
        .any(|id| id != "rclone" && canonical_hidden_id(id) == canonical_hidden_id(action))
}

// A hidden row leaves, and a separator that lost every row it divided leaves with it; order never changes.
pub fn apply_hidden(entries: &[Entry], hidden: &[String]) -> Vec<Entry> {
    let mut kept: Vec<Entry> = Vec::new();
    for entry in entries {
        if entry.separator {
            if kept.last().is_some_and(|last| !last.separator) {
                kept.push(entry.clone());
            }
            continue;
        }
        let id = if entry.id.is_empty() {
            &entry.action
        } else {
            &entry.id
        };
        if !is_hidden(hidden, id) {
            kept.push(entry.clone());
        }
    }
    while kept.last().is_some_and(|last| last.separator) {
        kept.pop();
    }
    kept
}

// Rail rows read the rail entry alone; Mount and Unmount never meet, and Open is the row's own click.
pub fn available_rail(id: &str, entry: &RailEntry) -> bool {
    let device = entry.group == "device";
    let volume = device && entry.kind == "volume";
    let phone = device && entry.kind == "phone";
    let share = entry.group == "network" && entry.kind == "share";
    let mounted = entry.mounted;
    match id {
        "unlockVolume" => volume && entry.locked,
        "mountVolume" => volume && !mounted && !entry.locked,
        "mountPhone" => phone && !mounted,
        "open" => (volume || phone || share) && mounted,
        "unmountVolume" => volume && mounted,
        "unmountPhone" => phone && mounted,
        "unmount" => share && mounted,
        "eject" => volume && mounted && (entry.removable || entry.loop_device),
        // Never on an open crypt, whose mapper names no drive.
        "flashImage" => {
            volume
                && entry.removable
                && !entry.read_only
                && !entry.device.starts_with("/dev/mapper/")
                && !entry.device.starts_with("/dev/dm-")
        }
        "hideDevice" => volume,
        "rename" | "editPlace" | "remove" => share && !entry.fixed,
        "removeFavourite" => entry.kind == "favourite",
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusal {
    pub disabled: bool,
    pub errored: bool,
    pub hint: Option<Text>,
}

// A link names itself; any other kind that is neither a file nor a folder is special, and an unread mode names nothing.
pub fn permissions_word(mode: u32) -> Option<Text> {
    match mode & S_IFMT {
        0 => None,
        S_IFLNK => Some(Text::Key("menu.state.symlink")),
        _ => Some(Text::Key("menu.state.special_file")),
    }
}

fn plain_kind(mode: u32) -> bool {
    matches!(mode & S_IFMT, S_IFREG | S_IFDIR)
}

// The mode describes the selected object itself, so a symlink never grants access to its unseen target.
pub fn permissions_entry(mode: u32, count: usize, modes: &[u32]) -> Refusal {
    if !modes.is_empty() {
        return match modes.iter().find(|mode| !plain_kind(**mode)) {
            Some(bad) => Refusal {
                disabled: true,
                errored: true,
                hint: permissions_word(*bad),
            },
            None => Refusal::default(),
        };
    }
    let allowed = count >= 1 && plain_kind(mode);
    // No selection refuses for want of an item, so it names no kind.
    let hint = if !allowed && count >= 1 {
        permissions_word(mode)
    } else {
        None
    };
    Refusal {
        disabled: !allowed,
        errored: !allowed,
        hint,
    }
}

// Only a single cursor-row regular file with a shebang and no execute bit at all.
pub fn can_make_executable(
    mode: u32,
    count: usize,
    has_shebang: bool,
    cursor_is_target: bool,
) -> bool {
    count == 1
        && has_shebang
        && cursor_is_target
        && mode & S_IFMT == S_IFREG
        && mode & ANY_EXECUTE_BIT == 0
}

// Exactly two marked regular files; links stay links.
pub fn can_compare(kinds: Option<&[u32]>) -> bool {
    kinds.is_some_and(|kinds| kinds.len() == 2 && kinds.iter().all(|kind| kind & S_IFMT == S_IFREG))
}

// A separator, a disabled row or a busy row is never the cursor; a step skips one and an end keeps the cursor.
pub fn step_row(rows: &[Entry], from: isize, delta: isize) -> isize {
    let mut at = from + delta;
    while at >= 0 && (at as usize) < rows.len() {
        if rows[at as usize].steppable() {
            return at;
        }
        at += delta;
    }
    from
}

// Flip at the far edge first, then shift only when neither side fits.
pub fn clamp(point: f32, size: f32, bounds: f32) -> f32 {
    let start = if point + size <= bounds {
        point
    } else {
        point - size
    };
    start.min((bounds - size).max(0.)).max(0.)
}
