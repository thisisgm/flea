//! The listing, background, Trash and Places menus built from one context, in inventory order.
use super::entry::{Entry, Id, Text};
use super::inventory::INVENTORY;
use super::rows;

#[path = "build_availability.rs"]
mod availability;

pub const S_IFMT: u32 = 0o170000;
pub const S_IFREG: u32 = 0o100000;
pub const S_IFDIR: u32 = 0o040000;
pub const S_IFLNK: u32 = 0o120000;
pub const ANY_EXECUTE_BIT: u32 = 0o111;
// The background offers these whatever Settings > Menus says; there the switches hide them from the file menu alone.
const BACKGROUND_KEEPS: [&str; 3] = ["openTerminal", "toggleHidden", "toggleLangMarks"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Background,
    Trash,
    Place,
    Rail,
}

impl Kind {
    fn letter(self) -> char {
        match self {
            Self::File => 'F',
            Self::Background => 'B',
            Self::Trash => 'T',
            Self::Place => 'P',
            Self::Rail => 'R',
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub default: bool,
}

/// What a rail row is, read off the rail's own entry and nothing else.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailEntry {
    pub group: String,
    pub kind: String,
    pub mounted: bool,
    pub locked: bool,
    pub removable: bool,
    pub loop_device: bool,
    pub read_only: bool,
    pub device: String,
    // True only when the saved place cannot be edited.
    pub fixed: bool,
}

/// The storage classes' thumbnail switches, as ui.json preview keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbPrefs {
    pub network: bool,
    pub phone: bool,
    pub usb: bool,
}

impl Default for ThumbPrefs {
    fn default() -> Self {
        Self {
            network: false,
            phone: false,
            usb: true,
        }
    }
}

/// Everything a menu open reads; the owner fills it once at open and again only to validate a choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub has_row: bool,
    pub selection_count: usize,
    pub row_mode: u32,
    pub row_is_file: bool,
    pub row_is_symlink: bool,
    pub row_is_image: bool,
    // A PDF or an office document, which Convert takes alone.
    pub row_is_document: bool,
    pub row_is_archive: bool,
    pub row_name: String,
    pub archive_name: String,
    // Issue 397: every marked name when several are marked and each is an archive file, else empty.
    pub archive_names: Vec<String>,
    pub flash_zip_member: String,
    pub selection_modes: Vec<u32>,
    // Each marked item's own type bits, None while the held rows cannot answer.
    pub compare_kinds: Option<Vec<u32>>,
    // How many marked items are images, for Convert and Combine Images over several.
    pub selection_images: usize,
    // Whether every marked item is a kind that prints faithfully.
    pub printable: bool,
    pub has_shebang: bool,
    pub cursor_is_target: bool,
    pub clipboard_available: bool,
    pub clipboard_image_available: bool,
    pub clipboard_text_available: bool,
    pub clipboard_watch_failed: bool,
    pub can_trash: bool,
    pub can_link: bool,
    pub dir_writable: bool,
    pub paste_writable: Option<bool>,
    pub archive_formats: Vec<String>,
    pub can_extract: bool,
    pub can_convert: bool,
    pub tag_submenu: Option<Vec<Entry>>,
    pub open_with_apps: Vec<App>,
    pub open_with_loaded: bool,
    // The catalogue missed the menu's deadline, so an empty list says nothing about the file's applications.
    pub open_with_late: bool,
    pub taildrop_installed: bool,
    pub taildrop_peers: Vec<Peer>,
    pub taildrop_refreshing: bool,
    pub taildrop_code: String,
    pub localsend_installed: bool,
    pub localsend_peers: Vec<Peer>,
    pub localsend_checking: bool,
    pub rclone_remotes: Vec<String>,
    pub dropbox_installed: bool,
    pub dropbox_path: String,
    pub dropbox_refreshing: bool,
    pub dropbox_code: String,
    pub row_in_dropbox: bool,
    pub flux_installed: bool,
    pub flux_refreshing: bool,
    pub flux_code: String,
    pub flux_peers: Vec<crate::ui_logic_send_share::flux::Peer>,
    // The AirDrop row: the bundled CLI present, its plugin on and the Wi-Fi able; on once the radio is up; each device with its phone mark.
    pub airdrop_installed: bool,
    pub airdrop_on: bool,
    pub airdrop_devices: Vec<(Peer, bool)>,
    pub scripts: Vec<Peer>,
    pub hidden: Vec<String>,
    pub show_hidden: bool,
    pub lang_marks: bool,
    pub storage_class: String,
    pub thumbs: ThumbPrefs,
    pub update_version: String,
    pub has_folder_sort: bool,
    pub sort_by: String,
    pub place_favourite: bool,
    pub trash_total: i64,
    pub busy: bool,
    // The listing is a history such as Recent, with no folder of its own to read a relative path from.
    pub recent: bool,
    pub rail: Option<RailEntry>,
}

#[path = "build_context_default.rs"]
mod context_default;

pub fn listing_entries(p: &Context) -> Vec<Entry> {
    listing_entries_with_actions(p, None)
}

pub fn listing_entries_with_actions(p: &Context, actions: Option<Entry>) -> Vec<Entry> {
    build_entries_with_actions(
        if p.has_row {
            Kind::File
        } else {
            Kind::Background
        },
        p,
        actions,
    )
}

// The Places rail's own, behind its Extras switch: off, the rail keeps the menu it has today.
pub fn place_entries(p: &Context) -> Vec<Entry> {
    if rows::is_hidden(&p.hidden, "placeMenu") {
        return Vec::new();
    }
    build_entries(Kind::Place, p)
}

pub fn trash_entries(total: i64, busy: bool) -> Vec<Entry> {
    build_entries(
        Kind::Trash,
        &Context {
            trash_total: total,
            busy,
            ..Context::default()
        },
    )
}

pub fn rail_entries(entry: &RailEntry) -> Vec<Entry> {
    build_entries(
        Kind::Rail,
        &Context {
            rail: Some(entry.clone()),
            ..Context::default()
        },
    )
}

pub fn build_entries(kind: Kind, p: &Context) -> Vec<Entry> {
    build_entries_with_actions(kind, p, None)
}

fn build_entries_with_actions(kind: Kind, p: &Context, mut actions: Option<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut group = "";
    for spec in INVENTORY {
        if !spec.kinds.contains(kind.letter()) {
            continue;
        }
        // Actions occupies the legacy Run Script slot when discovery found matching actions.
        let custom = (spec.id == "runScript").then(|| actions.take()).flatten();
        let id = custom.as_ref().map_or(spec.id, |row| row.id.as_ref());
        // Rail rows are never hideable.
        if kind != Kind::Rail
            && rows::is_hidden(&p.hidden, id)
            && !(kind == Kind::Background && BACKGROUND_KEEPS.contains(&id))
        {
            continue;
        }
        let entry = if let Some(row) = custom {
            row
        } else {
            let mut row = Entry::row(spec.id, Text::Key(spec.label), spec.glyph);
            row.action = Id::Borrowed(spec.action);
            if !availability::available(&mut row, spec, p, kind) {
                continue;
            }
            row
        };
        if !out.is_empty() && group != spec.group {
            out.push(Entry::separator());
        }
        group = spec.group;
        out.push(entry);
    }
    out
}
