//! tests/js/menu.js inventory cases, with the 0.4.0 board order, title case and hidden-not-dimmed rows.
use super::build::{listing_entries, rail_entries, trash_entries, Context, RailEntry, S_IFDIR};
use super::inventory::{spec_of, INVENTORY};
use super::testkit::*;
use std::collections::HashSet;

pub(super) fn st(change: impl FnOnce(&mut Context)) -> Context {
    let mut p = state();
    change(&mut p);
    p
}

#[test]
fn sol_menu_order_inventory_order_and_default_menus() {
    let i18n = english();
    let file = listing_entries(&state());
    // 0.4.0 adds Print, Combine Images and Send with rclone to the 57 rows v0.3.12 shipped; 0.4.1 adds Send with AirDrop, and Change Icon brings the total to 62.
    check(
        "Menus and Places inventory has 62 actions",
        INVENTORY.len(),
        62,
    );
    check(
        "inventory storage ids are unique",
        INVENTORY.iter().map(|s| s.id).collect::<HashSet<_>>().len(),
        62,
    );
    check("default image menu matches Menus specimen", actions(&file),
        "open,openWith,run,openAsText,cut,copy,paste,duplicate,rename,compress,convert,flashDrive,addToShelf,taildrop,dropbox,changeIcon,tags,toggleHidden,toggleLangMarks,trash".into());
    check(
        "code icons ship enabled with the existing code glyph",
        format!(
            "{}|{}",
            label(&i18n, entry(&file, "toggleLangMarks")),
            entry(&file, "toggleLangMarks").unwrap().glyph.unwrap()
        ),
        "Hide Code Icons|code".into(),
    );
    check(
        "code icons flip their verb live",
        label(
            &i18n,
            entry(
                &listing_entries(&st(|p| p.lang_marks = false)),
                "toggleLangMarks",
            ),
        ),
        "Show Code Icons".into(),
    );
    check(
        "Settings can hide the code-icons row",
        entry(
            &listing_entries(&st(|p| p.hidden = strings(&["toggleLangMarks"]))),
            "toggleLangMarks",
        )
        .is_none(),
        true,
    );
    let at = |a: &str| file.iter().position(|r| r.action == a).unwrap();
    check(
        "the code-icons row follows Show hidden files",
        at("toggleLangMarks"),
        at("toggleHidden") + 1,
    );
    check(
        "empty clipboard keeps Paste disabled",
        entry(&file, "paste").unwrap().disabled,
        true,
    );
    check(
        "populated clipboard enables Paste",
        entry(
            &listing_entries(&st(|p| p.clipboard_available = true)),
            "paste",
        )
        .unwrap()
        .disabled,
        false,
    );
    let folder = listing_entries(&st(|p| {
        p.row_mode = 0o040755;
        p.row_is_image = false;
        p.row_name = "Photos".into()
    }));
    check("folder omits run and open as text; Pane gives a folder no image or archive flag, so no conversion or extraction", actions(&folder),
        "open,openWith,cut,copy,paste,duplicate,rename,compress,addToShelf,taildrop,dropbox,changeIcon,addFavourite,tags,toggleHidden,toggleLangMarks,trash".into());
    check("background menu includes real creation actions in order", actions(&listing_entries(&st(|p| p.has_row = false))),
        "newFolder,newFile,paste,selectAll,openTerminal,addFavourite,sort,toggleHidden,toggleLangMarks,settings".into());
    // The HIG file-menu board closes with Move to Trash alone in the destructive group.
    let last_group: Vec<_> = file
        .split(|r| r.separator)
        .next_back()
        .unwrap()
        .iter()
        .map(|r| r.action.to_string())
        .collect();
    check(
        "Move to Trash is last, alone in the destructive group",
        last_group,
        strings(&["trash"]),
    );
    let all = listing_entries(&st(|p| {
        p.hidden.clear();
        p.clipboard_available = true;
        p.row_is_symlink = true;
        p.has_shebang = true;
        p.cursor_is_target = true
    }));
    let tail: Vec<_> = all
        .split(|r| r.separator)
        .next_back()
        .unwrap()
        .iter()
        .map(|r| r.action.to_string())
        .collect();
    check(
        "Move to Trash and Delete Permanently share the final group",
        tail,
        strings(&["trash", "deletePermanently"]),
    );
}

#[test]
fn update_and_favourite_rows() {
    let i18n = english();
    let background = listing_entries(&st(|p| {
        p.has_row = false;
        p.update_version = "0.3.4".into()
    }));
    let tail: Vec<_> = background[background.len() - 2..]
        .iter()
        .map(|r| format!("{}:{}", r.action, r.glyph.unwrap_or("")))
        .collect();
    check("a known newer build adds Update Flea under Settings, in the same group, with the download mark", tail.join(","), "settings:sliders,updateFlea:download".into());
    let update = entry(&background, "updateFlea").unwrap();
    check(
        "and its hint slot carries that version beside the status square",
        format!("{}|{}", hint(&i18n, Some(update)), update.hint_square),
        "0.3.4|true".into(),
    );
    check(
        "the Menus switch takes it away like any other row",
        entry(
            &listing_entries(&st(|p| {
                p.has_row = false;
                p.update_version = "0.3.4".into();
                p.hidden = strings(&["updateFlea"])
            })),
            "updateFlea",
        )
        .is_none(),
        true,
    );
    check(
        "a file row's menu never offers it",
        entry(
            &listing_entries(&st(|p| p.update_version = "0.3.4".into())),
            "updateFlea",
        )
        .is_none(),
        true,
    );
    check(
        "and neither does an empty version, which is what every state but available gives",
        entry(&listing_entries(&st(|p| p.has_row = false)), "updateFlea").is_none(),
        true,
    );
    // 0.4.0 hides Add to Favorites on a file instead of dimming it, since only a folder can be a favourite.
    check(
        "selected file cannot be pinned as a folder",
        entry(&listing_entries(&state()), "addFavourite").is_none(),
        true,
    );
    let dir = listing_entries(&st(|p| p.row_mode = 0o040755));
    check(
        "Favorites menu uses the displayed spelling",
        label(&i18n, entry(&dir, "addFavourite")),
        "Add to Favorites".into(),
    );
    check(
        "selected directory can be pinned",
        entry(&dir, "addFavourite").unwrap().disabled,
        false,
    );
    check(
        "multi-selection cannot pin a cursor sibling",
        entry(
            &listing_entries(&st(|p| {
                p.row_mode = 0o040755;
                p.selection_count = 2
            })),
            "addFavourite",
        )
        .is_none(),
        true,
    );
    check(
        "symlink metadata cannot pretend to be a directory",
        entry(
            &listing_entries(&st(|p| p.row_mode = 0o120777)),
            "addFavourite",
        )
        .is_none(),
        true,
    );
    check(
        "missing metadata cannot be pinned",
        entry(&listing_entries(&st(|p| p.row_mode = 0)), "addFavourite").is_none(),
        true,
    );
    check(
        "background pins the current folder without selected rows",
        entry(
            &listing_entries(&st(|p| {
                p.has_row = false;
                p.selection_count = 0
            })),
            "addFavourite",
        )
        .unwrap()
        .disabled,
        false,
    );
    check(
        "direct background builder ignores row eligibility",
        entry(
            &super::build::build_entries(super::build::Kind::Background, &state()),
            "addFavourite",
        )
        .unwrap()
        .disabled,
        false,
    );
    check(
        "a folder row keeps the directory type bits",
        0o040755 & super::build::S_IFMT,
        S_IFDIR,
    );
}

#[test]
fn trash_and_rail_rows() {
    let i18n = english();
    check(
        "empty Trash retains both disabled actions",
        actions(&trash_entries(0, false)),
        "open,restoreAll,emptyTrash".into(),
    );
    check(
        "empty Trash disables restore",
        entry(&trash_entries(0, false), "restoreAll")
            .unwrap()
            .disabled,
        true,
    );
    check(
        "empty Trash disables empty",
        entry(&trash_entries(0, false), "emptyTrash")
            .unwrap()
            .disabled,
        true,
    );
    check(
        "busy Trash disables destructive reactivation",
        entry(&trash_entries(4, true), "emptyTrash")
            .unwrap()
            .disabled,
        true,
    );
    check(
        "full idle Trash enables restore",
        entry(&trash_entries(4, false), "restoreAll")
            .unwrap()
            .disabled,
        false,
    );
    check(
        "Empty Trash gains the ellipsis and keeps the destructive ink at the end",
        format!(
            "{}|{}",
            label(&i18n, entry(&trash_entries(4, false), "emptyTrash")),
            entry(&trash_entries(4, false), "emptyTrash")
                .unwrap()
                .danger
        ),
        "Empty Trash\u{2026}|true".into(),
    );
    let glyphs = |rows: &[super::entry::Entry]| {
        rows.iter()
            .filter(|r| !r.separator)
            .map(|r| r.glyph.unwrap_or(""))
            .collect::<Vec<_>>()
            .join("|")
    };
    let share = RailEntry {
        group: "network".into(),
        kind: "share".into(),
        mounted: true,
        ..RailEntry::default()
    };
    check(
        "a mounted saved place opens like every other Flea menu",
        labels(&i18n, &rail_entries(&share)),
        "Open|Unmount|Rename…|Edit Address\u{2026}|Remove from Network".into(),
    );
    check(
        "and its marks are the main menu's own",
        glyphs(&rail_entries(&share)),
        "folder-open|drive|rename|sliders|minus".into(),
    );
    check(
        "a group change draws a separator",
        rail_entries(&share).iter().filter(|r| r.separator).count(),
        3,
    );
    let stick = RailEntry {
        group: "device".into(),
        kind: "volume".into(),
        device: "/dev/sda1".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    check(
        "a mounted volume offers Open, Unmount, Eject and Flash image",
        labels(&i18n, &rail_entries(&stick)),
        "Open|Unmount|Eject|Flash Image…".into(),
    );
    check(
        "Mount and Unmount share the drive mark",
        glyphs(&rail_entries(&stick)),
        "folder-open|drive|eject|file".into(),
    );
    let idle = RailEntry {
        mounted: false,
        removable: false,
        ..stick.clone()
    };
    check(
        "an unmounted volume offers the mount its activation does",
        labels(&i18n, &rail_entries(&idle)),
        "Mount".into(),
    );
    let saved = RailEntry {
        mounted: false,
        ..share.clone()
    };
    check(
        "an unmounted saved place keeps Rename, Edit address and Remove from Network",
        labels(&i18n, &rail_entries(&saved)),
        "Rename…|Edit Address\u{2026}|Remove from Network".into(),
    );
    let fav = RailEntry {
        group: "favourite".into(),
        kind: "favourite".into(),
        ..RailEntry::default()
    };
    check(
        "a favourite with the Places menu off is INVENTORY's own row, never a bare Remove",
        labels(&i18n, &rail_entries(&fav)),
        "Remove from Favorites".into(),
    );
    check(
        "New tab keeps its own label",
        i18n.tr(spec_of("openTab").unwrap().label),
        "Open in New Tab".into(),
    );
    check(
        "Add to shelf keeps its label and the shelf's own glyph",
        format!(
            "{}|{}",
            i18n.tr(spec_of("shelf").unwrap().label),
            spec_of("shelf").unwrap().glyph
        ),
        "Add to Shelf|shelf".into(),
    );
    check(
        "the rail menu signals that Rename takes input",
        label(&i18n, rail_entries(&saved).first()),
        "Rename…".into(),
    );
    let crypt = RailEntry {
        device: "/dev/mapper/luks-1".into(),
        ..stick.clone()
    };
    check(
        "Flash image never shows on an open crypt",
        labels(&i18n, &rail_entries(&crypt)),
        "Open|Unmount|Eject".into(),
    );
    check(
        "no rail entry offers nothing",
        super::build::build_entries(super::build::Kind::Rail, &Context::default()).len(),
        0,
    );
}
