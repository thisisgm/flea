//! Flyout entry lists, column header menu rows, archive/disk-image helpers, and external thumbnail rows.
use super::super::build::{Context, ThumbPrefs};
use super::super::entry::{Entry, Id, Text};

// The flyout's tail row, the only way into the Open With dialog.
pub const OPEN_WITH_OTHER: &str = "__another__";
// The Sort By flyout's forget row; the folder sort's forget branch reads this spelling.
pub const SORT_DEFAULT: &str = "__default__";
// The backend's own orders, so the flyout never offers one it would refuse.
pub const SORT_ORDERS: [(&str, &str); 5] = [
    ("name", "menu.sort.name"),
    ("size", "menu.sort.size"),
    ("mtime", "menu.sort.modified"),
    ("btime", "menu.sort.created"),
    ("kind", "menu.sort.kind"),
];

// The Copy As flyout: seven leaves in board order, letters on the key hint slot.
pub fn copy_as_entries() -> Vec<Entry> {
    vec![
        Entry::leaf("copyPath", Text::Key("menu.copy_as.path"))
            .with_glyph("file-text")
            .with_key_hint("p"),
        Entry::leaf("copyRelative", Text::Key("menu.copy_as.relative"))
            .with_glyph("corner-down-right")
            .with_key_hint("r"),
        Entry::leaf("copyName", Text::Key("menu.copy_as.name"))
            .with_glyph("type")
            .with_key_hint("n"),
        Entry::leaf("copyStem", Text::Key("menu.copy_as.stem"))
            .with_glyph("type")
            .with_key_hint("e"),
        Entry::leaf("copydirpath", Text::Key("menu.copy_as.folder"))
            .with_glyph("folder")
            .with_key_hint("f"),
        Entry::leaf("copyUri", Text::Key("menu.copy_as.uri"))
            .with_glyph("globe")
            .with_key_hint("u"),
        Entry::leaf("copyQuoted", Text::Key("menu.copy_as.quoted"))
            .with_glyph("terminal")
            .with_key_hint("s"),
    ]
}

// l and h open and close a flyout, so the Paste As letters are L, a and H.
pub fn paste_as_entries() -> Vec<Entry> {
    vec![
        Entry::leaf("pasteLink", Text::Key("menu.paste_as.link"))
            .with_glyph("symlink")
            .with_key_hint("L"),
        Entry::leaf("pasteAbsoluteLink", Text::Key("menu.paste_as.absolute"))
            .with_glyph("symlink")
            .with_key_hint("a"),
        Entry::leaf("pasteHardLink", Text::Key("menu.paste_as.hard"))
            .with_glyph("copy")
            .with_key_hint("H"),
    ]
}

// A hidden row still opens its flyout, built from the action.
pub fn flyout_entries(action: &str) -> Vec<Entry> {
    match action {
        "copyAs" => copy_as_entries(),
        "pasteAs" => paste_as_entries(),
        _ => Vec::new(),
    }
}

// A history listing such as Recent has no folder of its own, so Relative Path hides there as a row that cannot act does.
pub fn flyout_leaves(action: &str, history: bool) -> Vec<Entry> {
    let mut leaves = flyout_entries(action);
    if history {
        leaves.retain(|leaf| leaf.id != "copyRelative");
    }
    leaves
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submenu {
    None,
    Refuse,
    Row(usize),
    Lone,
}

// Which flyout c or P opens: the drawn row's, a lone one for a hidden row, or a refusal.
pub fn submenu_for(action: &str, entries: &[Entry], clipboard_available: bool) -> Submenu {
    // A Tags row carries its own leaves in tag_submenu, so it has no fixed flyout list here.
    if flyout_entries(action).is_empty() && action != "tags" {
        return Submenu::None;
    }
    if let Some(index) = entries.iter().position(|entry| entry.action == action) {
        return if entries[index].disabled || !entries[index].has_submenu() {
            Submenu::Refuse
        } else {
            Submenu::Row(index)
        };
    }
    if action == "pasteAs" && !clipboard_available {
        return Submenu::Refuse;
    }
    if action == "tags" {
        return Submenu::None;
    }
    Submenu::Lone
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lone {
    Moved,
    Unknown,
    Fire(String),
}

// A moved selection outranks an unknown leaf; a rail or header menu has no selection to move.
pub fn lone_choice(
    action: &str,
    id: &str,
    for_rail: bool,
    for_header: bool,
    has_row: bool,
    opened: &str,
    now: &str,
) -> Lone {
    let known = flyout_entries(action)
        .iter()
        .any(|leaf| !leaf.separator && leaf.id == id);
    if !for_rail && !for_header && has_row && opened != now {
        return Lone::Moved;
    }
    if !known {
        return Lone::Unknown;
    }
    Lone::Fire(format!("{action}:{id}"))
}

// Sort By marks the order in effect with a checkmark rather than repeating the sort mark on every row.
pub fn sort_entries(has_own: bool, current: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = SORT_ORDERS
        .iter()
        .map(|(id, key)| Entry {
            check: Some(*id == current),
            ..Entry::leaf(*id, Text::Key(key))
        })
        .collect();
    if has_own {
        out.push(Entry::separator());
        out.push(Entry {
            check: Some(false),
            ..Entry::leaf(SORT_DEFAULT, Text::Key("menu.sort.default"))
        });
    }
    out
}

// The one mark every row of an open flyout draws unless the row carries its own.
pub fn submenu_glyph(action: &str) -> &'static str {
    match action {
        "taildrop" => "server",
        "runScript" => "terminal",
        "sort" => "sort",
        _ => "archive",
    }
}

pub fn hidden_row(show_hidden: bool) -> (&'static str, &'static str) {
    if show_hidden {
        ("menu.row.hide_hidden", "eye-off")
    } else {
        ("menu.row.show_hidden", "eye")
    }
}

pub fn code_icons_label(lang_marks: bool) -> &'static str {
    if lang_marks {
        "menu.row.hide_code_icons"
    } else {
        "menu.row.show_code_icons"
    }
}

// The column header's rows; Name is never offered, a hidden column reads Show and a drawn one Hide.
pub fn header_entries(hidden_cols: &[String], show_hidden: bool) -> Vec<Entry> {
    const COLUMNS: [(&str, &str, &str, &str); 5] = [
        (
            "mode",
            "menu.header.show_mode",
            "menu.header.hide_mode",
            "lock",
        ),
        (
            "size",
            "menu.header.show_size",
            "menu.header.hide_size",
            "drive",
        ),
        (
            "date",
            "menu.header.show_date",
            "menu.header.hide_date",
            "download",
        ),
        (
            "created",
            "menu.header.show_created",
            "menu.header.hide_created",
            "clock",
        ),
        (
            "kind",
            "menu.header.show_kind",
            "menu.header.hide_kind",
            "type",
        ),
    ];
    let mut out: Vec<Entry> = COLUMNS
        .iter()
        .map(|(key, show, hide, glyph)| {
            let shown = !hidden_cols.iter().any(|col| col == key);
            let mut entry = Entry::row(
                Id::Owned(format!("col:{key}")),
                Text::Key(if shown { hide } else { show }),
                glyph,
            );
            entry.id = Id::Borrowed("");
            entry
        })
        .collect();
    out.push(Entry::separator());
    let (label, glyph) = hidden_row(show_hidden);
    out.push(Entry {
        id: Id::Borrowed(""),
        ..Entry::row("toggleHidden", Text::Key(label), glyph)
    });
    out
}

// The probed formats only, then the password row where 7z is present, since bsdtar writes no encryption.
pub fn compress_entries(formats: &[String]) -> Vec<Entry> {
    let mut out: Vec<Entry> = formats
        .iter()
        .map(|f| Entry::leaf(f.clone(), Text::Data(format!(".{f}"))).with_glyph("file"))
        .collect();
    if formats.iter().any(|f| f == "7z") {
        out.push(Entry::separator());
        out.push(
            Entry::leaf("compressPassword", Text::Key("menu.compress.password")).with_glyph("key"),
        );
    }
    out
}

fn ends_with(lower: &str, suffix: &str) -> bool {
    lower.len() >= suffix.len() && lower.ends_with(suffix)
}

// A disk image by name, longest form first so .img.xz wins over .img; a zip needs one such member.
pub fn image_kind(name: &str) -> &'static str {
    const TABLE: [(&str, &str); 8] = [
        (".img.xz", "xz"),
        (".img.gz", "gz"),
        (".img.zst", "zst"),
        (".img.bz2", "bz2"),
        (".iso", "iso"),
        (".img", "img"),
        (".raw", "raw"),
        (".zip", "zip"),
    ];
    let lower = name.to_lowercase();
    TABLE
        .iter()
        .find(|(suffix, _)| lower.len() > suffix.len() && lower.ends_with(suffix))
        .map_or("", |(_, kind)| kind)
}

pub fn is_disk_image(name: &str, zip_member: &str) -> bool {
    match image_kind(name) {
        "" => false,
        "zip" => !matches!(image_kind(zip_member), "" | "zip"),
        _ => true,
    }
}

// The missing program a disabled Extract names: only bsdtar offers tar and only 7z offers 7z.
pub fn extract_hint(formats: &[String]) -> &'static str {
    if formats.iter().any(|f| f == "7z") {
        "menu.extract.no_bsdtar"
    } else if formats.iter().any(|f| f == "tar") {
        "menu.extract.no_7zip"
    } else {
        "menu.extract.no_tool"
    }
}

// Absent for none and for a disk image, which lists and never extracts; disabled with its reason for no reader.
// Issue 397: a selection made only of archives runs one extract per archive, so it is offered for several too.
pub fn extract_entry(entry: &mut Entry, p: &Context, count: usize) -> bool {
    let several = count > 1 && p.archive_names.len() == count;
    if !(several || p.row_is_archive && count == 1) {
        return false;
    }
    let names = if several {
        &p.archive_names[..]
    } else {
        std::slice::from_ref(&p.archive_name)
    };
    if names
        .iter()
        .any(|name| ends_with(&name.to_lowercase(), ".iso"))
    {
        return false;
    }
    if !p.can_extract {
        entry.disabled = true;
        entry.hint = Some(Text::Key(extract_hint(&p.archive_formats)));
        entry.hint_wrap = true;
    }
    true
}

fn class_key(storage_class: &str) -> Option<&'static str> {
    match storage_class {
        "network" => Some("menu.class.network"),
        "phone" => Some("menu.class.phone"),
        "usb" => Some("menu.class.usb"),
        _ => None,
    }
}

pub fn class_on(storage_class: &str, thumbs: ThumbPrefs) -> bool {
    match storage_class {
        "network" => thumbs.network,
        "phone" => thumbs.phone,
        "usb" => thumbs.usb,
        _ => true,
    }
}

// Present only on network, phone or USB storage, labelled for the class and its state.
pub fn ext_thumbs_entry(entry: &mut Entry, storage_class: &str, thumbs: ThumbPrefs) -> bool {
    let Some(class) = class_key(storage_class) else {
        return false;
    };
    let template = if class_on(storage_class, thumbs) {
        "menu.row.hide_thumbnails"
    } else {
        "menu.row.show_thumbnails"
    };
    entry.label = Some(Text::KeyArg(template, class));
    true
}
