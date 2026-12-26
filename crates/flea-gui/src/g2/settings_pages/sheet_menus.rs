//! The keyboard sheet's menu source: the cursor row's menu, hidden rows included, with each dead row's reason.
use crate::state::Shell;
use flea::ui_logic_context_menus::{self as mn1, build::Context as MenuContext, Entry};
use flea::ui_logic_settings_pages::{
    palette::Eligibility,
    sheet::{MenuEntry, MenuLeaf},
    Text,
};

// Board keymap-dead: a paste row with nothing on the clipboard says so at its end.
const NOTHING_TO_PASTE: &str = "paste.nothing";
const READ_ONLY: &str = "palette.reason.read_only";

impl Shell {
    pub(crate) fn sheet_menu_context(&self) -> Option<(usize, bool, MenuContext)> {
        let side = self.focus_side;
        let host = self.panes[side].as_ref()?;
        let cursor = host.pane.cursor;
        // As the menu key decides it: a listing with rows has a cursor row, even one scrolled out of the held window.
        let background = host.pane.held.total == 0;
        let rows = if background {
            Vec::new()
        } else if host.selected.is_empty() {
            vec![cursor]
        } else {
            host.selected.clone()
        };
        let mut context = self.listing_menu_context(side, &rows, cursor, background);
        self.archive_context(side, &mut context);
        Some((side, background, context))
    }

    /// The focused pane's cursor-row menu as the sheet searches it, so a row Settings hides is still found.
    pub(crate) fn sheet_menus(&self) -> Vec<MenuEntry> {
        let mut ignored = Eligibility::default();
        let Some((side, background, context)) = self.sheet_menu_context() else {
            return Vec::new();
        };
        let rows = self.listing_menu_entries(side, background, context.clone(), Vec::new());
        self.sheet_menu_snapshot(side, &context, &rows, &mut ignored)
    }

    /// Computes the focused pane's menu rows and populates folder/paste eligibility from the same menu verdict.
    pub(crate) fn sheet_menu_snapshot(
        &self,
        side: usize,
        context: &MenuContext,
        rows: &[Entry],
        elig: &mut Eligibility,
    ) -> Vec<MenuEntry> {
        let dir_writable = context.dir_writable;
        let files_clip = context.clipboard_available;
        let move_clip =
            files_clip || context.clipboard_image_available || context.clipboard_watch_failed;
        let paste_clip = move_clip || context.clipboard_text_available;
        let sheet_files_clip = files_clip || context.clipboard_watch_failed;
        let paste_writable = context.paste_writable.unwrap_or(dir_writable);
        let has_ext_thumbs = self.panes[side]
            .as_ref()
            .and_then(|host| host.sizes.class())
            .is_some_and(|class| matches!(class, "network" | "phone" | "usb"));
        let has_update = !self.menu_update_version().is_empty();
        let paste_entry = rows.iter().find(|entry| entry.action == "paste");
        let paste_as_entry = rows.iter().find(|entry| entry.action == "pasteAs");
        elig.set(Eligibility::DIR_WRITABLE, dir_writable);
        elig.set(Eligibility::HAS_CLIPBOARD, files_clip);
        elig.set(Eligibility::HAS_PASTE_CLIPBOARD, paste_clip);
        elig.set(Eligibility::HAS_MOVE_CLIPBOARD, move_clip);
        elig.set(
            Eligibility::PASTE_WRITABLE,
            paste_entry.is_some() && paste_writable,
        );
        elig.set(
            Eligibility::CAN_PASTE,
            paste_entry.is_some_and(|entry| !entry.disabled),
        );
        elig.set(
            Eligibility::CAN_PASTE_AS,
            paste_as_entry.is_some_and(|entry| !entry.disabled),
        );
        elig.set(Eligibility::HAS_EXT_THUMBS, has_ext_thumbs);
        elig.set(Eligibility::HAS_UPDATE, has_update);
        sheet_entries(rows, paste_clip, sheet_files_clip)
    }
}

/// Menu rows as the sheet's query reads them; Paste As, which the menu drops while nothing is held, stays as a dead row.
pub(crate) fn sheet_entries(
    entries: &[Entry],
    paste_clip: bool,
    files_clip: bool,
) -> Vec<MenuEntry> {
    let mut out: Vec<MenuEntry> = entries
        .iter()
        .filter(|entry| !entry.separator)
        .map(|entry| sheet_entry(entry, paste_clip, files_clip))
        .collect();
    if !files_clip && !out.iter().any(|entry| entry.action == "pasteAs") {
        out.push(MenuEntry {
            label: Text::Key("menu.row.paste_as"),
            action: "pasteAs".into(),
            disabled: true,
            reason: Text::Key(NOTHING_TO_PASTE),
            ..MenuEntry::default()
        });
    }
    out
}

fn sheet_entry(entry: &Entry, paste_clip: bool, files_clip: bool) -> MenuEntry {
    let reason = if !entry.disabled {
        Text::Empty
    } else if entry.action.as_ref() == "paste" {
        Text::Key(if !paste_clip {
            NOTHING_TO_PASTE
        } else {
            READ_ONLY
        })
    } else if entry.action.as_ref() == "pasteAs" {
        Text::Key(if !files_clip {
            NOTHING_TO_PASTE
        } else {
            READ_ONLY
        })
    } else {
        entry.hint.as_ref().map_or(Text::Empty, text)
    };
    MenuEntry {
        label: entry.label.as_ref().map_or(Text::Empty, text),
        action: entry.action.to_string(),
        disabled: entry.disabled,
        reason,
        danger: entry.danger,
        separator: false,
        submenu: entry
            .submenu
            .iter()
            .flatten()
            .filter(|leaf| !leaf.separator)
            .map(|leaf| MenuLeaf {
                id: leaf.id.to_string(),
                label: leaf.label.as_ref().map_or(Text::Empty, text),
                disabled: leaf.disabled,
                reason: if leaf.disabled {
                    leaf.hint.as_ref().map_or(Text::Empty, text)
                } else {
                    Text::Empty
                },
                ..MenuLeaf::default()
            })
            .collect(),
    }
}

fn text(value: &mn1::Text) -> Text {
    match value {
        mn1::Text::Key(key) => Text::Key(key),
        mn1::Text::Count(key, count) => Text::Count(key, *count, Vec::new()),
        mn1::Text::KeyArg(key, arg) => Text::Args(key, vec![Text::Key(arg)]),
        mn1::Text::Data(value) => Text::data(value.clone()),
    }
}
